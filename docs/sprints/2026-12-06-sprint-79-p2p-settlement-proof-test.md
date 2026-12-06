# Sprint 79 — P2P settlement proof: both wallets reflect correct balances

**Date:** 2026-12-06
**Status:** Planned

## Goal

After a two-node borrow cycle completes, running `urace settle status` on each node shows the correct UCR balance reflecting the borrow transaction. A test asserts both ledgers are consistent (Node A debited, Node B credited).

## Background

The `CreditLedger` on each node is an HMAC-chained journal (`state/credit_ledger.jsonl`). After Sprint 76, Node B receives a `LedgerCredit` message and credits itself. After Sprint 77, the two-node test asserts balances.

The settlement manager reads the `CreditLedger` balance and compares against `min_settle_threshold` before auto-settling. Currently `SettlementManager::auto_detect()` uses environment key auto-detection.

`urace settle status` calls `handle_settle` in `main.rs`. After Sprint 65, it reads the credit ledger balance.

A "proof" in this context means: the JSONL ledger journal for each node can be replayed independently and produce the correct final balance.

## Gap

1. No test replays the credit journal after a borrow and verifies the balance.
2. `CreditLedger::replay_from_journal()` correctness is not specifically tested for the borrow-earn pattern.
3. `seq_monotonic` field (mentioned in CLAUDE.md) for tamper detection is not tested in the two-node context.

## Changes required

### `core/crates/urace-ledger/tests/credit_ledger_borrow_proof.rs` (new)

```
1. Create two CreditLedger instances in separate tempdirs.
2. Debit A: credit_a.debit("daemon", 500, "p2p_borrow", Some("task-1"))
3. Credit B: credit_b.credit("daemon", 500, "p2p_earn", Some("task-1"))
4. Close and re-open both ledgers (replay from journal).
5. Assert credit_a.balance("daemon") == initial_a - 500.
6. Assert credit_b.balance("daemon") == 500.
7. Assert both ledgers have seq_monotonic: entries are in order with no gaps.
```

### `core/crates/urace-ledger/src/credit_ledger.rs`

Verify `CreditLedger::replay_from_journal()` exists and correctly restores balance from JSONL.

Add `CreditLedger::verify_sequence_integrity() -> bool` — checks that all `seq` values are strictly monotonic and gapless. Returns `false` on tampered ledger.

### `core/crates/urace-web/src/state_reader.rs`

In `read_credit_totals()`, add `sequence_integrity_ok: bool` field that calls `verify_sequence_integrity`.

### `core/crates/urace/src/main.rs` — `handle_settle`

Print `[!!] WARNING: ledger sequence integrity check failed` when `verify_sequence_integrity()` returns false.

## Acceptance criteria

```sh
cargo test -p urace-ledger -- credit_ledger_borrow_proof
# both ledger balances correct after replay

cargo test -p urace-ledger -- ledger_sequence_integrity
# tampered journal detected

cargo test  # workspace green
```

## Dependencies

Sprint 76 (UCR transfer), Sprint 65 (urace settle status)
