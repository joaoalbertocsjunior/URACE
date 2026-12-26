# urace-p2p-analysis

## Role
P2P observability: graph monitoring, network health, reputation diversity, peer improvement suggestions.

## Entry points
- src/lib.rs — exports.
- src/graph_monitor.rs — peer-graph topology monitor.
- src/network_health.rs — aggregate health metrics.
- src/reputation_diversity.rs — diversity scoring.
- src/peer_improvement.rs — improvement suggestions.

## Local commands
cd core && cargo build -p urace-p2p-analysis -j1
cd core && cargo test --lib -p urace-p2p-analysis -j1

## Pitfalls
- Read-only analysis surface; never dispatch peer operations from here — use urace-p2p.
- Metrics are advisory; do not feed into consensus, mint, or slashing paths.
- Depends on urace-p2p; keep this dependency one-way to avoid cycles.
