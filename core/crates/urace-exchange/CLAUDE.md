# urace-exchange

## Role
P2P feature market: capability/fragment catalog, composition, equity, price-ceiling, semantic dedup, gap detection, runtime feature registry.

## Entry points
- src/lib.rs — module surface
- src/feature_catalog.rs, src/genesis_catalog.rs, src/runtime_features.rs — catalogs
- src/composition.rs, src/composition_pricing.rs, src/dependency_dag.rs — composition logic
- src/fragment.rs, src/fragment_registry.rs, src/fragment_store.rs, src/fragment_availability.rs — fragment layer
- src/feature_equity.rs, src/set_equity.rs, src/equity_auto_trade.rs — equity trading
- src/semantic_dedup.rs, src/price_ceiling.rs, src/gap_detector.rs — quality gates
- src/bridge.rs, src/meta_logic_envelope.rs, src/size_class_registry.rs — Rule A bridge + Rule E size-class promotion
- src/fair_quote.rs, src/borrow_quality_gate.rs — 17-axis FairQuote + quality/savings guarantee gate (Parity #1)

## Local commands
cd core && cargo build -p urace-exchange -j1
cd core && cargo test --lib -p urace-exchange -j1

## Owned invariants
- Composition authority invariant: composed capability's authority must be ⊆ union of constituent fragments. Enforced in `composition.rs::check_authority_amplification`. Never bypass.
- Rule A (bridge authority intersection): `Bridge::new` rejects self-loop and any intersection tag outside `src_scope ∩ dst_scope`. `BridgeRegistry::union` is fail-closed on unknown id. Composed authority is extended by `composite_bridge_union` in the amplification check.
- Rule E (size-class binding): `MetaLogicEnvelope.size_class` is immutable per envelope id; promotion applies only to NEW mints. `SizeClassRegistry` advances the active class when occupancy ≥ `promotion_threshold × capacity` (default 0.75), never above the governance `ceiling`.
- FairQuote 17-axis parity: every borrow quote is qualified by `FairQuote` with deterministic integer-bps pricing in `[base/2, base×2]`. Per-axis delta ∈ `[-2_000, +4_000]` bps; aggregate ∈ `[-5_000, +10_000]` bps. No `f64` on quote path.
- Borrow quality + savings guarantee: `check_quality_and_savings` enforces `quality_bps ≥ executor_direct_quality_bps` AND `priced_ucr < executor_direct_cost_ucr` for every quote.

## Pitfalls
- `composition.rs::check_authority_amplification` is the only legal composition gate — do not add an alternate code path.
- Fragment store and feature catalog have overlapping identifiers; keep ID scoping explicit.
- Equity auto-trade reads live price data; guard with a mock in tests.
