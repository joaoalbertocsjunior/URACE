# Sprint 76 — UCR transfer: borrower pays, lender earns

**Date:** 2026-12-06
**Status:** Planned

## Goal

After a successful P2P borrow, Node A's credit ledger is debited `bid_ucr` and Node B's credit ledger is credited `bid_ucr`. Both operations are §62z-gated. The debit/credit are atomic in the sense that a failed credit is logged but does not roll back the debit (append-only ledger invariant).

## Background

The P2P debit/credit already exists in `work_dispatch.rs:342–444`:
- `ctx.credit_ledger.debit("daemon", bid_ucr, "p2p_borrow", ...)` — debits Node A.
- `ctx.credit_ledger.credit(&peer.peer_id, bid_ucr, "p2p_earn", ...)` — credits Node B's peer_id **in Node A's local ledger**.

This is the problem: Node A and Node B have separate `CreditLedger` instances on separate nodes. Node A crediting `peer.peer_id` in its own ledger does not update Node B's balance.

For single-node tests this is fine (both are in the same process). For real two-node operation, Node B needs to receive a "you've been paid" notification and update its own credit ledger.

## Gap

1. No cross-node ledger credit message exists in the P2P wire protocol.
2. Node B never knows it was paid by Node A.
3. No `KademliaMessage::LedgerCredit` variant.
4. No test verifies that Node B's local `CreditLedger` reflects the earn after a borrow.

## Changes required

### `core/crates/urace-p2p/src/transport.rs`

Add `KademliaMessage::LedgerCredit` variant:
```rust
LedgerCredit {
    from_peer_id: String,
    amount_ucr: i64,
    work_ref: String,
    task_id: String,
    signature: String, // Ed25519 signature of (from_peer_id||amount_ucr||task_id)
}
```

### `core/crates/urace-p2p/src/p2p_service.rs`

After `dispatch_to_peer` succeeds in `work_dispatch.rs`, Node A sends `LedgerCredit` to `peer.peer_addr`:
```rust
let credit_msg = KademliaMessage::LedgerCredit {
    from_peer_id: "daemon".to_owned(),
    amount_ucr: bid_ucr,
    work_ref: "p2p_earn".to_owned(),
    task_id: task.task_id.clone(),
    signature: sign_credit_message(&ctx.hmac_key, bid_ucr, &task.task_id),
};
transport.send_to(&credit_msg, &peer.peer_addr).await?;
```

Add `handle_ledger_credit(msg, credit_ledger)` in the inbound loop: verifies signature, calls `credit_ledger.credit(from_peer_id, amount_ucr, "p2p_earn", Some(task_id))`.

### `core/crates/urace-p2p/tests/ucr_transfer.rs` (new)

```
1. Start two P2PService nodes A and B in-process.
2. A's credit_ledger starts with balance 10000 UCR.
3. Run a borrow (bid_ucr = 500).
4. Assert A.credit_ledger.balance("daemon") == 9500.
5. Assert B.credit_ledger.balance("daemon") == 500.
```

## Acceptance criteria

```sh
cargo test -p urace-p2p -- ucr_transfer_borrower_pays_lender_earns
# both balances correct after borrow

cargo test  # workspace green
```

## Dependencies

Sprint 75 (borrow execution), Sprint 42 (cross-peer UCR settlement)
