# Sprint 65 — UCR mint confirmed end-to-end: balance readable via CLI

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

After a completed goal mint, `urace status --json` shows a non-zero `total_ucr_issued` field, and `urace settle status` shows the pending UCR balance. The operator can verify mint happened without reading log files.

## Background

`LoopStatus::total_ucr_issued` is updated in `cycle.rs:85` and persisted to `~/.urace/state.json`. `urace status` reads this via `load_status` in `mod.rs:115`.

`handle_mint_signal` in `settlement_trigger.rs:60` credits `ctx.credit_ledger`. The credit ledger journal is at `state/credit_ledger.jsonl`.

`urace settle status` subcommand in `main.rs` calls `handle_settle` which reads the settlement manager's status. It does NOT currently read the credit ledger balance.

The `state_reader.rs` in `core/crates/urace-web/src/state_reader.rs` has `read_credit_totals()` that reads the credit journal. This is used by the web UI but not by the CLI `settle status`.

## Gap

1. `urace settle status` reads settlement manager status but not `credit_ledger.balance("daemon")`.
2. `urace status` JSON output has `total_ucr_issued` but no `pending_settlement_ucr` breakdown.
3. No `urace balance` shortcut command for quick UCR balance check.
4. `LoopStatus::total_ucr_issued` is populated only at cycle end — during a long cycle the value is stale.

## Changes required

### `core/crates/urace/src/main.rs` — `handle_settle`

In the `SettleSubcmd::Status` branch (around where `handle_settle` is called), also read the credit ledger:
```rust
let credit_path = root.join("state").join("credit_ledger.jsonl");
let hmac_key = derive_journal_key(root);
if let Ok(cl) = CreditLedger::open(&credit_path, hmac_key) {
    let balance = cl.balance("daemon").unwrap_or(0);
    println!("UCR balance (daemon):  {} UCR", balance);
    println!("UCR balance (USD est): ${:.6}", balance as f64 * urace_cost::UCR_TO_USD_DEFAULT);
}
```

### `core/crates/urace/src/cli.rs`

Add `Commands::Balance` variant:
```
urace balance
  Shows current UCR balance and estimated USD value.
```

### `core/crates/urace/src/main.rs`

Add `handle_balance(root: &Path)`:
- Opens `CreditLedger`.
- Prints balance in UCR and USD estimate.
- If JSON flag: `{"ucr": N, "usd_estimate": X}`.

### `core/crates/urace/src/main.rs` — `handle_status`

Add `pending_settlement_ucr` to the JSON output by reading the credit ledger.

## Acceptance criteria

```sh
# After running a cycle that produces a mint:
urace status --json | jq '.total_ucr_issued'
# → non-zero integer

urace settle status
# → shows "UCR balance (daemon): N UCR"

urace balance
# → "UCR balance: N UCR  (~$X.XXXXXX)"

cargo test  # workspace green
```

## Dependencies

Sprint 62 (CI integration test proves mint fires), Sprint 54 (settlement default path)
