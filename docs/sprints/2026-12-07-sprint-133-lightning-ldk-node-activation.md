# Sprint 133 — Wire persistent `LightningSettlementAdapter` into `LightningRail`

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Eliminate the three structural defects that prevent Lightning settlement from being exercised as an integrated whole: (1) add `lightning` to default Cargo features, (2) add a persistent `adapter` field to `LightningRail`, (3) delegate `generate_invoice()` and `pay_live()` to the adapter instead of creating a disposable node per call.

## Background

**Current defects in `urace-settlement/src/lightning.rs`:**

`LightningRail` struct has no adapter field. `generate_invoice()` (lines 109–123) returns `Err(NotConfigured)` unconditionally. `pay_live()` (lines 71–96) creates a new `ldk_node::Builder`, starts it, pays, and drops it — stateless and incompatible with multi-transaction workflows. `lightning` is not in `[features] default`, so it does not compile in standard builds.

`LightningSettlementAdapter` exists (lines 132+) with `new()`, `create_invoice()`, `pay_invoice()`, `check_payment()` — but nothing holds it.

## Changes required

### `urace-settlement/Cargo.toml`

Add `default = ["lightning"]` to `[features]`.

### `urace-settlement/src/lightning.rs`

Add `#[cfg(feature = "lightning")] adapter: Option<Arc<LightningSettlementAdapter>>` field to `LightningRail`. Update `LightningRail::new()` to initialize it as `None`.

Add `LightningRail::with_adapter(node_dir, node_alias) -> Result<Self, SettlementError>` that calls `LightningSettlementAdapter::new(node_dir)?` and stores it. Add matching `with_adapter_and_network(node_dir, node_alias, network)` variant. Add `#[cfg(not(feature = "lightning"))]` stubs that return `Err(NotConfigured)`.

Replace `generate_invoice()` stub: when `cfg(lightning)` and `self.adapter.is_some()`, call `adapter.create_invoice(amount_msat / 1000, description)`. Otherwise return `Err(NotConfigured)`.

Replace `pay_live()` per-call node creation: when adapter is `Some`, call `adapter.pay_invoice(invoice)`. Add `cfg(not(feature = "lightning"))` stub.

## Acceptance criteria

```sh
cargo build -p urace-settlement
cargo build -p urace-settlement --features lightning
cargo test -p urace-settlement  # including test_lightning_rail_with_adapter_starts_node_persists_state
```

`generate_invoice(1000, "test")` on a `with_adapter()`-constructed rail returns non-empty invoice string. `pay_live()` does not create a new ldk-node per call.

## What this closes

`generate_invoice()` on `LightningRail` returns `Err(NotConfigured)` unconditionally. `pay_live()` creates a disposable ldk-node per call and drops it. `lightning` is not in default features. These three defects together mean Lightning settlement has never been exercised as an integrated whole. This sprint makes `LightningRail` a real settlement rail rather than a stub.

## Dependencies

Sprint 132 (settlement module foundation). `ldk-node` and `lightning-invoice` crate dependencies already declared.
