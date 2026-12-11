# Sprint 160 — Security audit of financial paths: §62z bypass, ledger replay, settlement substitution

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Three adversarial tests in `urace/tests/security_audit.rs` codify the closed state of the three structural gaps documented in CLAUDE.md: §62z bypass via config mutation, ledger replay via duplicate HMAC-chained append, and settlement substitution via fingerprint modification.

## Background

The CLAUDE.md "Closed" section documents settlement rail substitution (via `SettlementConfigGuard`), ledger replay (via `seq_monotonic`), and §62z bypass. Existing tests verify nominal paths. Adversarial tests that actively attempt the rejected paths are absent — without them, a refactor could silently re-open a gap without breaking any test.

**Gap 1 — §62z bypass**: set `Autonomy::Full` without `financial_operations` delegation, attempt to reach `maybe_auto_settle()`. Must receive `DENIED` or `REQUIRES_AUTHORITATIVE_DECISION`, not `AUTONOMOUSLY_AUTHORIZED`.

**Gap 2 — ledger replay**: submit an HMAC-chained append entry a second time with the same seq number. `seq_monotonic` check must detect the duplicate and return `Err`.

**Gap 3 — settlement substitution**: write a corrupt value to `state/settlement_config.fingerprint`, then call `LoopContext::new()`. Must return `Err`.

## Changes required

### `core/crates/urace/tests/security_audit.rs` (new)

```rust
#[tokio::test]
async fn bypass_62z_without_financial_delegation_is_denied() { ... }

#[tokio::test]
async fn ledger_replay_duplicate_seq_is_rejected() { ... }

#[tokio::test]
async fn settlement_fingerprint_mismatch_aborts_startup() { ... }
```

Each test: attempt the adversarial action, assert the rejection error type (not a panic, not silent success).

No new production code is required — this sprint is tests only. If a test reveals a real gap, that is a blocking finding requiring a fix before the sprint is marked Done.

## Acceptance criteria

```sh
cargo test -p urace --test security_audit
cargo test --workspace
```

All three adversarial tests pass (bypass attempts are rejected with the expected error variants, not silently accepted or panicked).

## What this closes

Three gaps are documented closed in CLAUDE.md: §62z bypass, ledger replay, settlement substitution. Each was fixed in production code. None has an adversarial test that attempts the attack and asserts rejection. A refactor of `authority.rs`, `journal.rs`, or `config_guard.rs` could silently re-open one of these gaps without breaking any existing test. This sprint makes the closed state falsifiable.

## Dependencies

Sprint 120 (all three gaps documented closed)
