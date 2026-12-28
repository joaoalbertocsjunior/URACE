# Live-Network Operator Guide

← [Glossary](05_glossary.md)

---

> **Scope note.** This document describes the behavior of operator-run
> networks that run the URACE reference implementation. The Solidity
> contracts referenced here ship as source in the reference implementation;
> signing, key custody, mainnet deployment, and any resulting on-chain
> artifacts are operator-run and are not endorsed by the Linux Foundation
> or LFDT. Settlement rails, pool mechanics, and custody operations are
> performed by independent network participants.

---

## Who this is for

You are running — or preparing to run — a node that participates in the live USDC-settled network: a hot-multisig signer, a custody operator, a treasury-reserve monitor, or anyone who touches on-chain state. This guide covers the specific flows that only exist on mainnet, not on the solo-mode runtime.

If you only run `urace run --solo`, you do not need this document. Nothing here is invoked under solo mode.

---

## Custody architecture, briefly

Reserves backing outstanding UCR live in two places:

| Layer | Contract | Role |
|-------|----------|------|
| **Cold** | `UraceColdReserve.sol` (immutable, non-upgradable) | Principal store. USDC-only. Address fixed at deploy time. |
| **Hot** | Safe multisig (3-of-5 by default) | Operational buffer for sweep-in / sweep-out against the cold reserve. |

Only views on the cold reserve are upgradable — via `UraceColdReserveViewProxy`. The principal flow itself is permanent. All settlement rails converge on USDC (see the `PegConfig` / settlement-rail-hierarchy invariant in CLAUDE.md); Lightning is behind the `lightning` cargo feature and disabled by default.

---

## Reserved principals

The PDP in `urace-authority/src/pdp.rs` recognises three reserved principal IDs, each tied to a disjoint allow-list. No principal can act outside its list — the test `allowlists_are_disjoint` in that file enforces three-role separation.

| Principal ID | What it does | Allow-listed operations |
|--------------|-------------|------------------------|
| `auto-proposer-treasury` | Automatic emergency dispatch from the treasury breaker | `FreezeMinting`, `HaltProtocol` |
| `operator` | Human operator for on-chain contract moves | `governance.emergency.CustodyMigration`, `governance.emergency.RollbackParameter`, `governance.emergency.QuarantinePeerList` |
| `signer` | Hot-multisig signer-set governance | `governance.signer_set.AddSigner`, `.RemoveSigner`, `.RotateSigner`, `.ChangeThreshold` |

The constants are exported from `urace-authority::pdp`: `AUTO_PROPOSER_ID`, `OPERATOR_ID`, `SIGNER_ID`, plus their `*_ALLOWED_OPS` arrays. The signer role cannot submit emergency proposals; the operator role cannot alter the signer set.

---

## Signer onboarding end-to-end

Adding or rotating a hot-multisig signer is a governance-timelocked flow. The CLI never submits an on-chain transaction — it encodes calldata and a Safe tx hash that signers co-sign through the Safe UI. Full subcommand list, verified in `crates/urace/src/cli_governance.rs`:

| Subcommand | What it does |
|-----------|--------------|
| `custody-propose-add-signer` | Propose adding a signer + target threshold |
| `custody-propose-remove-signer` | Propose removing a signer |
| `custody-propose-rotate-signer` | Propose swapping one signer for another |
| `custody-propose-change-threshold` | Propose a new threshold without changing the set |
| `custody-list-proposals` | Show pending + activated proposals |
| `custody-list-signers` | Show the current signer set |
| `custody-encode-tx` | Encode Safe calldata + tx hash for an activated proposal |

Example — add a signer:

```bash
./target/debug/urace governance \
  --action custody-propose-add-signer \
  --peer-id 12D3KooWABCD... \
  --evm-address 0xAA...BB \
  --new-threshold 3
```

Rules enforced at propose time:

- **PDP gate**: `AuthorizationPipeline::permissive().evaluate(...)` runs with principal `signer` before anything is written. Non-signer-set operations reject.
- **Timelock**: `DEFAULT_SIGNER_TIMELOCK_EPOCHS = 72`. Setting `--activation-epoch` closer than 72 epochs from now fails via `urace_governance::custody_governance::check_signer_set_timelock`.
- **Threshold legality**: `threshold ≤ signer count` after the change is enforced by `SignerSet::apply` in `urace-governance/src/custody_governance.rs`.

Proposals persist to `state/custody_signers.json` (schema: `CustodyStore`). After the activation epoch is reached, `custody-encode-tx --proposal-id <id>` prints:

- Safe calldata (0x-hex) via `SafeHotMultisigAdapter::encode_add_owner` / `encode_remove_owner` / `encode_swap_owner` / `encode_change_threshold`
- Deterministic Safe tx hash via `compute_safe_tx_hash`

Signers then co-sign offline in the Safe UI. The CLI's job stops at encoding.

---

## Custody migration (swapping the cold or hot contract)

A full custody swap — new cold reserve address, new hot multisig address — is the single most dangerous governance action. It is wired behind a dedicated emergency-proposal variant with stricter gates than the standard emergency flow.

**Variant**: `EmergencyAction::CustodyMigration { new_cold_reserve_address, new_hot_multisig_address, activation_epoch, rationale }` in `urace-schema/src/emergency_vote.rs`.

**Gates**:

| Gate | Value | Where |
|------|-------|-------|
| Quorum fraction | `CUSTODY_MIGRATION_QUORUM_FRACTION = 0.50` of vUCR supply | `emergency_vote.rs` |
| Minimum timelock | `CUSTODY_MIGRATION_MIN_TIMELOCK_EPOCHS = 72` epochs between propose and activation | `validate_activation_timelock` |
| Proposer allow-list | `OPERATOR_ID` only — `AUTO_PROPOSER_ID` is explicitly blocked | PDP in `pdp.rs` |
| Audit event on pass | `custody_migration_activated` emitted by `EmergencyDispatcher` | `emergency_dispatch.rs` |

The auto-proposer cannot migrate custody. The operator must propose, a 50% weighted quorum must pass, and the activation epoch must sit at least 72 epochs out. The on-chain contract swap is dispatched by `EmergencyDispatcher::activate` after the vote passes — the dispatcher logs at `warn!` and emits the audit event, but the actual contract swap transaction is still a human-co-signed Safe tx.

---

## Treasury breaker — what happens when the reserve ratio dips

The treasury breaker is the automatic kill-switch for mint. It runs once per epoch, at the tail of `run_one_cycle` in `urace-runtime/src/runtime_loop/cycle.rs` (see `run_treasury_breaker(ctx)` at the epoch-tail call site).

**State machine** (`urace-economics/src/treasury_breaker.rs::TreasuryBreakerState`):

- `Closed` — healthy; mint allowed
- `Open` — tripped; mint blocked
- `Recovering { positive_epochs }` — ratio recovered but trial period ongoing

**Config** (`urace-config::TreasuryBreakerConfig`, defaults):

| Field | Default | Meaning |
|-------|---------|---------|
| `trip_reserve_ratio_floor` | `1.02` | Trip when live ratio falls below this value |
| `consecutive` | `3` | Trip only after N consecutive sub-floor samples |
| `recovery` | `7` | Require N consecutive healthy samples to re-close from Recovering |
| `enabled` | `true` | Master switch |

**When it trips**:

1. `TreasuryBreaker::record_epoch` moves `Closed → Open`.
2. Runtime routes the event to `EmergencyDispatcher::on_breaker_trip("treasury-ratio", epoch)`.
3. Dispatcher emits `EmergencyProposal::FreezeMinting` under reserved `AUTO_PROPOSER_ID`.
4. `AtomicMintPauseHook::pause()` flips the shared `mint_frozen: Arc<AtomicBool>` to `true`.
5. On the next mint attempt, `settlement_trigger::handle_mint_signal` reads `mint_frozen` (Acquire) and emits `AuditKind::Custom("mint_frozen")` instead of proceeding.

The breaker never frees itself optimistically — recovery requires `consecutive` healthy samples via `Recovering → Closed`, which also unpauses the mint hook. Audit stream grep terms: `treasury_breaker_tripped`, `mint_frozen`, and (on recovery) the dispatcher's unfreeze audit.

---

## Reconciliation cadence

The `CustodyReconciler` in `urace-settlement/src/custody_reconciliation.rs` reads live balances from both sides and decides whether a hot→cold or cold→hot rebalance should be scheduled. It runs **≤ once per epoch** (reconciliation-cadence invariant).

Call signature:

```rust
reconciler.reconcile(epoch, outstanding_ucr_units).await
```

What it does, verified from `custody_reconciliation.rs`:

- Queries `ColdReserveClient::query_balance_u128()` and `SafeHotMultisigAdapter::query_balance_u128()` over RPC. Failures surface as `ReconError::RpcFailure`.
- Computes a `RebalanceAction` relative to `CustodyConfig` targets.
- Dedups against `pending_releases`: `has_pending_release(now)` prunes expired timestamps before `compute_rebalance_action` schedules anything, so a mid-flight release is never double-scheduled.
- Returns a `ReconciliationReport` recording the decision.

The reconciler never submits a transaction. Scheduling produces human-visible output; the hot→cold USDC transfer is encoded via `SafeHotMultisigAdapter::encode_transfer_to_cold` and co-signed in the Safe UI, same as signer-set changes.

The live-balance variant of `CustodyReconciler` is gated behind the `evm-alloy` cargo feature; builds without it fall back to the stub constructor `new_stub` which is only used in tests.

---

## Reserve oracle wiring

Subsidy backing (`FundingRegistry::check_backing_invariant`) reads from a `ReserveOracle` trait rather than internal bookkeeping. The trait is in `urace-economics/src/reserve_oracle.rs`:

```rust
pub trait ReserveOracle: Send + Sync {
    fn query_reserves(&self) -> Result<(u128, u128), ReserveOracleError>;
}
```

Two implementations ship:

| Oracle | Where | When to use |
|--------|-------|-------------|
| `BookkeepingReserveOracle` | `urace-economics/src/reserve_oracle.rs` | Default / solo mode — serves fixed cold/hot values from bookkeeping |
| `HotColdReserveOracle` | `urace-settlement/src/hot_multisig_adapter.rs` (feature `evm-alloy`) | Mainnet — reads cold + hot USDC balances via RPC |

To wire the live oracle into a `FundingRegistry`:

```rust
let oracle = Arc::new(HotColdReserveOracle::new(cold_client, safe_adapter));
let registry = FundingRegistry::with_reserve_oracle(oracle);
```

If no oracle is wired, `measured_reserve()` falls back to `total_pool_balance()`. The backing invariant then evaluates against bookkeeping only — acceptable on solo mode, not acceptable on mainnet. The subsidy-backing invariant in CLAUDE.md requires `check_backing_invariant(peg_rate, reserve_ratio)` to pass before any `claim_contributor_subsidy` or `claim_relay_subsidy` succeeds.

---

## Public reserve dashboard

The reserve-transparency invariant exposes three unauthenticated, uncached endpoints in `urace-web/src/routes/reserve.rs`:

| Route | Returns |
|-------|---------|
| `GET /reserve` | HTML dashboard rendered from `reserve.html` |
| `GET /reserve.json` | Live reserve snapshot (JSON) |
| `GET /proof-of-reserves/latest` | Most recent atomic daily report |
| `GET /proof-of-reserves/:date` | Specific daily report, `YYYY-MM-DD` |

These routes are intentionally public — anyone auditing the reserve should be able to hit them without a key. The invariant also forbids caching. Do not put an auth proxy or CDN cache in front of them.

---

## Audit events to watch

| Event | When emitted |
|-------|-------------|
| `treasury_breaker_tripped` | Breaker transitioned to `Open` in a given epoch |
| `mint_frozen` | Mint attempt suppressed because `mint_frozen == true` |
| `custody_migration_activated` | `EmergencyAction::CustodyMigration` passed quorum and dispatched |
| `governance.signer_set.*` (via PDP) | Any signer-set operation evaluated through the PDP |

All audit records are HMAC-chained via `urace-ledger`; signatures protect integrity, not confidentiality.

---

## Troubleshooting

- **A mint attempt logged `mint_frozen` but no breaker trip appears in the same epoch.** The breaker's `Open` state persists across epochs — check prior epochs for `treasury_breaker_tripped`, and confirm the recovery condition (`recovery` consecutive healthy samples) has not been met.
- **`custody-encode-tx` reports "proposal not activated".** The proposal's `activation_epoch` has not yet been reached. `custody-list-proposals` shows pending/activated status.
- **PDP rejects a signer-set proposal with "SIGNER_ID may only submit ..."**. The CLI's PDP gate expects principal `signer`. The error names the proposed operation — confirm it is one of the four signer-set operations.
- **`custody_migration_activated` never fires despite a passing vote.** Check the `activation_epoch`: migration proposals cannot bypass the 72-epoch minimum timelock, and `validate_activation_timelock` rejects earlier dates at propose time.
- **Reserve dashboard shows a lower ratio than internal bookkeeping.** Confirm a `HotColdReserveOracle` is wired into the running `FundingRegistry`. Without it, backing invariant and dashboard can diverge.

---

← [Glossary](05_glossary.md)
