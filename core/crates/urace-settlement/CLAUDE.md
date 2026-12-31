# urace-settlement

## Role
Economic settlement rails: EVM (USDC) via alloy, Lightning (ldk-node, feature-gated), hot-multisig custody, bulk router, chain anchor, custody reconciliation, payment proofs.

## Entry points
- src/lib.rs — module surface
- src/settlement_manager.rs — top-level manager (public API)
- src/evm.rs, src/evm_alloy.rs — EVM stablecoin rail
- src/lightning.rs, src/managed_lightning.rs — Lightning rail (behind `lightning` feature)
- src/hot_multisig_adapter.rs — hot-multisig custody
- src/shamir_custody.rs — Shamir k-of-n signer-key custody + audit journal (Phase 7c)
- src/bulk_router.rs — routes amounts ≥ bulk threshold
- src/custody_reconciliation.rs — `CustodyReconciler::reconcile` (≤ once per epoch)
- src/chain_anchor.rs, src/payment_proof.rs, src/journal_reader.rs, src/rail_adapters.rs

## Local commands
cd core && cargo build -p urace-settlement -j1
cd core && cargo test --lib -p urace-settlement -j1

## Owned invariants
- Settlement rail hierarchy: EVM stablecoin (USDC) is preferred; 1 UCR base unit = 1 microUSDC. Lightning is bulk-only for amounts ≥ `PegConfig.lightning_bulk_threshold_units` (default 100_000_000).
- Lightning dormancy invariant: Lightning behind `lightning` cargo feature, disabled by default. Default build must never resolve a path through `managed_lightning`.
- Reconciliation cadence invariant: `CustodyReconciler::reconcile` runs ≤ once per epoch; rebalance actions are idempotent against in-flight schedules.

## Pitfalls
- `settlement_manager.rs` has a manual `Debug` impl (recent fix); do not derive `Debug` on it.
- Default build must not compile a `managed_lightning` path — guard with `#[cfg(feature = "lightning")]`.
- `bulk_router.rs` chooses rail by threshold — never force Lightning below threshold or EVM above threshold without governance.
