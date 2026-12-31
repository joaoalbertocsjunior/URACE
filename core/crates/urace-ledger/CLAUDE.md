# urace-ledger

## Role
Append-only HMAC-SHA256-chained JSONL ledger with atomic writes. Holds the UNIT constant, acceptance-reward accounting, burn-on-redemption, and provenance journal.

## Entry points
- src/lib.rs — module surface, UNIT constant re-exports
- src/journal.rs, src/persistent_ledger.rs, src/atomic_write.rs — storage primitives
- src/acceptance_reward.rs — reward accounting
- src/burn_on_redemption.rs — redemption burn ledger
- src/double_entry.rs, src/economic_ledger.rs, src/ledger_economics.rs — economic bookkeeping
- src/merkle_audit.rs, src/compaction.rs, src/ledger_sync.rs — audit + compaction
- src/drift_outcome_journal.rs — HMAC-chained log of every `DriftBondOutcome`
- src/purchase_record.rs — Rule E PurchaseRecord with immutable `size_class_at_purchase` + delivery gate

## Local commands
cd core && cargo build -p urace-ledger -j1
cd core && cargo test --lib -p urace-ledger -j1

## Owned invariants
- UNIT = `100_000_000` (10^8 UCR). Never hardcode a different scale; always import from this crate.
- Burn-on-redemption invariant: every UCR→USDC redemption pairs with `BurnOnRedemptionLedger::burn` and a `TokenLedger::total_supply` decrement. Supply and outstanding USDC claims never diverge.
- D5 burn scope invariant: `burn_on_redemption::check_burn_scope` + `burn_scoped` reject `EconomyScope::MetaOnly` — only Required claims can be burned on redemption (MetaOnly produces no redeemable UCR).
- Drift outcome chain invariant: every `DriftBondLedger::resolve` call appends one `DriftOutcomeEntry` via `DriftOutcomeJournal::append`; MAC chain + prev_mac link must verify byte-identical on replay. Self-resolution (`principal == resolver`) and backwards epoch rejected at the journal as defense-in-depth.
- Rule E delivery gate: `PurchaseRecord.size_class_at_purchase` is immutable; `check_delivery` rejects any delivered class that differs from the recorded class. Later promotion of the exchange's active class never retroactively rewrites outstanding purchases.

## Pitfalls
- All writes go through `atomic_write.rs` (tmp + rename); do not write JSONL files directly.
- Ledger lines are HMAC-chained — never rewrite an existing line; append-only.
- Mint path requires `score_delta > 0` upstream (mint gate) before calling any mint function here.
