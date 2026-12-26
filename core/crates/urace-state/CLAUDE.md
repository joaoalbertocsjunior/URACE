# urace-state

## Role
Runtime state stores: scope priority, asset registry, feature index, reputation categories, workflow state, decision records, inbox, self-metrics, resource usage, append-only store.

## Entry points
- src/lib.rs — module exports.
- src/append_store.rs — append-only persistence primitive used by other stores.
- src/asset_registry.rs, src/feature_index.rs — asset and feature lookup.
- src/scope_priority.rs, src/reputation_categories.rs — scoring inputs.
- src/workflow_state.rs, src/accepted_state.rs, src/accepted_state_store.rs — workflow and acceptance.
- src/decision_record.rs, src/inbox.rs, src/self_metrics.rs, src/resource_usage.rs — audit, queue, telemetry.

## Local commands
cd core && cargo build -p urace-state -j1
cd core && cargo test --lib -p urace-state -j1

## Pitfalls
- Depends on urace-ledger and urace-authority; state mutations must flow through ledger-append, not direct writes.
- Uses dashmap + parking_lot; avoid holding a DashMap guard across .await points.
- Self-metrics are advisory, not canonical — do not use for consensus or mint decisions.
