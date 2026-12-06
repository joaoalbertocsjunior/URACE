# Sprint 105 — CHANGELOG and semantic versioning

**Date:** 2026-12-06
**Status:** Planned

## Goal

All crates in the workspace have a consistent version (`0.1.0` for pre-release, `1.0.0` for release). A `CHANGELOG.md` documents breaking changes since Sprint 1. `cargo publish --dry-run` succeeds for the top-level `urace` crate.

## Background

`core/Cargo.toml` workspace file defines crate versions. Currently all crates are at `0.1.0` (assumed — needs verification via `cargo metadata`).

The OSS release invariant from CLAUDE.md (§"Implement = document same PR") requires that features documented in CLAUDE.md correspond to implemented and tested code.

`cargo publish` requires:
- All `[dependencies]` to have version constraints (no `path`-only deps in published crates).
- `license`, `description`, `repository` fields in `[package]`.
- No `publish = false` on crates intended for crates.io.

## Gap

1. No `CHANGELOG.md` exists.
2. Crate `[package]` sections may be missing `license`, `description`, `repository`.
3. `path` dependencies between workspace crates will block publish unless released in dependency order.
4. No `publish = false` on internal helper crates that should not be published.

## Changes required

### `CHANGELOG.md` (new, top-level)

```markdown
# CHANGELOG

## Unreleased (pre-release 0.1.0)

### Added (Sprints 1–106)
- §62z authority gate with HMAC-chained audit ledger
- P2P Kademlia routing with sybil/collateral admission
- OpenHands executor integration with stub server
- UCR mint on qualified goal completion (score_delta > 0)
- Settlement rails: none-confirmed, managed_lightning, EVM stub
- Empirical P2P cost savings (≥30% measured over real UDP)
- Feature index (asset registry + publish/borrow protocol)
- 24h safe-mode run with daily budget ceiling

### Security
- Settlement fingerprint guard prevents unauthorized rail changes
- §62z financial-scope exemption for settlement and financial operations
- Append-only HMAC-chained ledger (journal.rs)
- Seccomp sandbox on Linux for executor tasks
```

### All `core/crates/*/Cargo.toml`

Add to each `[package]` section:
```toml
license = "Apache-2.0"
description = "..."  # one-line description
repository = "https://github.com/urace-io/urace"
```

Add `publish = false` to internal crates: `urace-benchmarking`, `urace-schema`.

### `core/Cargo.toml`

Verify all inter-crate `path` dependencies also have `version = "0.1.0"` so `cargo publish --dry-run` can resolve them.

### CI workflow

```yaml
- name: Cargo publish dry-run
  run: cargo publish --dry-run -p urace
```

## Acceptance criteria

```sh
cargo publish --dry-run -p urace
# → "Packaged N files; dry run complete"

CHANGELOG.md exists and covers Sprints 1–106 highlights.

cargo test  # workspace green
```

## Dependencies

Sprint 104 (public API cleanup), Sprint 71 (Tier 1 done), Sprint 90 (Tier 2 done)
