# 06 — P2P, Settlement Rails, Custody — DRAFT

Normative source: `core/crates/urace-p2p/`, `core/crates/urace-settlement/`.

## 6.1 Transport

Kademlia DHT plus gossip. Peer identity: libp2p peer ID.

## 6.2 Sybil collateral

Every peer **MUST** post `urace-p2p::sybil_collateral` to participate. The collateral is tied to peer ID. Collateral is slashable on protocol violation (ledger misreporting, relay-hop inflation, broker key exfiltration).

## 6.3 Rate limit + replay

Every trust boundary (DHT, RPC, CLI, HTTP) **MUST** enforce per-peer token-bucket rate-limiting weighted by sybil-collateral weight. `(nonce, epoch)` replay protection **MUST** use a dedup window ≥ 2 epochs.

## 6.4 Settlement rail hierarchy

Primary: EVM / USDC. 1 UCR = 1 µUSDC. Bulk ≥ `PegConfig.lightning_bulk_threshold_units` (default 10⁸) routes to Lightning. Selection deterministic; no operator discretion.

## 6.5 Lightning dormancy

Lightning is `lightning`-feature-gated and governance-approved re-enable. Default build **MUST NOT** resolve `managed_lightning`.

## 6.6 Cold reserve

`UraceColdReserve.sol` principal flow immutable. Views upgradable via `UraceColdReserveViewProxy`. USDC-only. Fixed address.

## 6.7 Custody reconciliation

`CustodyReconciler::reconcile` ≤ once per epoch. Actions **MUST** be idempotent against in-flight schedules.

## 6.8 Reserve transparency

`/reserve` and `/reserve.json` **MUST** be public and uncached. `/proof-of-reserves/*` **MUST** publish atomically per day.

## 6.9 Idempotency

Settlement + ledger writes **MUST** be idempotent by `(op_id, epoch)`. Retries **MUST NOT** double-mint or double-burn.

## 6.10 Shutdown

Binaries **MUST** handle SIGINT / SIGTERM with a 30-second drain. Audit journal **MUST** fsync. In-flight ledger writes **MUST** flush.
