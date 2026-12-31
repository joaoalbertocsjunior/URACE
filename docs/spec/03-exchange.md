# 03 — Exchange, Composition, Envelope, Bridge — DRAFT

Normative source: `core/crates/urace-exchange/`, `core/crates/urace-artifacts/`.

## 3.1 Feature catalog

The exchange **MUST** maintain a feature catalog keyed by stable `feature_id`. Each entry carries: `authority_scope`, `size_class`, `quality_floor`, `evidence_grade`, `price_curve`.

## 3.2 Fragment composition

A composite feature is a set of constituent fragments. The composer **MUST** enforce:

```
composite.authority ⊆ ⋃(constituents.authority) ∪ ⋃(bridges.authority_intersection)
```

Enforcement site: `urace-exchange/src/composition.rs::check_authority_amplification`.

## 3.3 Bridge (Rule A, Phase 6)

A `Bridge` connects two envelopes. Construction **MUST** enforce:

```
bridge.authority_intersection ⊆ src.authority_scope ∩ dst.authority_scope
```

Additional caps:

- `|bridges| ≤ 2 × |envelopes|` (fan-out bound, `BridgeValidator`).
- `max_bridge_chain_depth = 8`.
- Bridges **MUST** be gossiped on P2P with signed timestamp; view-fork detection via `urace-p2p::consensus`.

## 3.4 Meta-logic envelope

`MetaLogicEnvelope.size_class` is immutable per envelope ID. Class promotion applies only to *new* mints — never to existing envelopes.

## 3.5 size_class in purchase (Rule E, Phase 6)

`PurchaseRecord.size_class_at_purchase` locks at purchase. Delivery **MUST** match the recorded class. Composite `size_class = max(constituents.size_class)`, locked at composition.

`SizeClass` **MUST** be monotonic by construction; no demotion API exists.

`SizeClassRegistry` promotes active class when occupancy ≥ 0.75 of class capacity (governance-overridable ceiling).

## 3.6 Envelope store (glue module)

`urace-exchange::envelope_store` **MUST** provide a unified `fetch(envelope_id, size_class, anchor_id)` wrapping `EncryptedArtifactStore` + `AuthorizedKeyBroker` (k-of-n Shamir) + `ContentRelayPath`. This is the single entry point; direct store access is prohibited.

## 3.7 Composition guard in intake

The intake pipeline (clause 1.7) **MUST** compute capability closure pre-dispatch and reject on excess, mirroring the exchange-side enforcement.
