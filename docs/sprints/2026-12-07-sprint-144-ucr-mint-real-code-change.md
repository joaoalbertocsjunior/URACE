# Sprint 144 — UCR mint verification after real code change

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Verify that UCR credits are minted to the daemon peer upon successful task completion with real code changes, and that the append-only journal records the entry with a valid `seq_monotonic` field.

## Background

`CreditLedger.balance_for(peer_id)` and `CreditLedger.credit(peer_id, amount_ucr, reason, reference_id)` are the key APIs. The mint trigger is `AcceptanceRewardEngine` when `quality_score >= threshold`. The journal `seq_monotonic` field (from Sprint 69) detects tampering by gap in sequence numbers.

## Changes required

### `urace/tests/openhands_real.rs`

Add test `openhands_real_ucr_mint_on_acceptance` (skips if env vars absent):

1. Build `LoopContext`, record `baseline = ctx.credit_ledger.balance_for("daemon").unwrap_or(0)`.
2. Create goal, run one cycle via `ctx.run_one_cycle().await`.
3. Assert `ctx.credit_ledger.balance_for("daemon") > baseline`.
4. Call `ctx.credit_ledger.journal().verify_integrity()`.
5. Find most recent CREDIT entry for `peer_id = "daemon"`.
6. Assert entry exists, `amount_ucr > 0`, and `seq_monotonic > 0`.

## Acceptance criteria

```sh
OPENHANDS_URL=http://localhost:3000 ANTHROPIC_API_KEY=sk-ant-... \
    cargo test -p urace --test openhands_real -- --ignored openhands_real_ucr_mint_on_acceptance
```

Balance increases. CREDIT journal entry exists. `seq_monotonic` is positive. `verify_integrity()` passes.

## What this closes

UCR mint on real code change has never been tested. `credit()` is proven only in unit tests with synthetic inputs. Without this test, the token economy claim — that completing real work earns UCR — is unverifiable beyond unit-level assertion.

## Dependencies

Sprint 143 (Requeue logic). `ctx.credit_ledger` and `journal().verify_integrity()` must be accessible from test.
