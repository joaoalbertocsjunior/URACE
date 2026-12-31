# 05 — Governance, Upgrade, Emergency — DRAFT

Normative source: `core/crates/urace-governance/`, `core/crates/urace-upgrade/`.

## 5.1 Epoch anchor

Epochs **MUST** anchor to the Bitcoin block height. A dead-man force-advance **MUST** trigger after `max_wall_seconds_per_epoch` (default 14 400 s). Epoch counters **MUST NOT** regress.

## 5.2 Automatic emergency dispatch

Treasury trips **MUST** emit under the reserved `AUTO_PROPOSER_ID`. The PDP **MUST** restrict the auto-proposer to `FreezeMinting` and `HaltProtocol` only. Any other proposal class from this proposer **MUST** be rejected.

## 5.3 Two-phase upgrade

The launcher **MUST** validate every upgrade candidate before activation. Exit code semantics:

- `75` — re-validate (candidate reports a soft fault).
- `76` — one retry allowed; subsequent failure escalates to rollback.

The rollback path **MUST** be tested in CI on every release candidate (both exit 75 and 76 branches).

## 5.4 Bicameral upgrade

Upgrade classes:

| Class | Requires governance | Requires equity ratification | Canary shadow-shard |
|---|---|---|---|
| `EconomicsTouching` | yes | yes | yes |
| `Constitutional` | yes | yes | yes |
| `SecurityHotfix` | no (bypass) | yes | yes |
| `Routine` | yes | no | yes |

Canary shadow-shard **MUST** precede the A / B flip for every class.

## 5.5 Custody governance

Hot-multisig changes **MUST** flow through a `peg_change_timelock_epochs` timelock. The threshold **MUST** satisfy `threshold ≤ signer count`. Signer-set compromise recovery proceeds via emergency proposal under 5.2.

## 5.6 Breakers

- `TreasuryBreaker` (clause 4.17).
- Additional circuit breakers **MUST** emit on the audit journal and route through the PDP.
