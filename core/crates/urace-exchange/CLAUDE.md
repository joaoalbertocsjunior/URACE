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

## Local commands
cd core && cargo build -p urace-exchange -j1
cd core && cargo test --lib -p urace-exchange -j1

## Owned invariants
- Composition authority invariant: composed capability's authority must be ⊆ union of constituent fragments. Enforced in `composition.rs::check_authority_amplification`. Never bypass.

## Pitfalls
- `composition.rs::check_authority_amplification` is the only legal composition gate — do not add an alternate code path.
- Fragment store and feature catalog have overlapping identifiers; keep ID scoping explicit.
- Equity auto-trade reads live price data; guard with a mock in tests.
