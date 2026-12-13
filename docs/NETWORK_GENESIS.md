# URACE Network Genesis

This document records what Sprint 199 establishes and why it matters.

---

## What "network genesis" means

URACE has a Kademlia DHT, gossip registry, borrow protocol, and UCR transfer mechanism — all implemented and tested in-process or over local loopback. Network genesis is the moment these mechanisms first operate between separate machines under real network conditions.

Three things must happen for the first time:

1. A bootstrap node is reachable from the internet (Sprint 197)
2. A new install discovers it via DNS TXT record without manual configuration (Sprint 198)
3. A borrower node receives a lender's gossiped feature cache and can serve it without calling the executor directly (Sprint 199)

Sprint 199 is the proof of step 3.

---

## What the proof establishes

**Before Sprint 199:** Every cross-node test ran in-process or over loopback. `P2PService` instances shared the same process memory. No feature announcement ever crossed a real network boundary.

**After Sprint 199:** The gossip pipeline is proven end-to-end across machines:

```
Lender machine                    Bootstrap node              Borrower machine
─────────────────────────────     ──────────────────────      ─────────────────────────
urace run --cycles 1
  → feature registered
  → AssetAnnouncement gossip ──→  relays gossip ──────────→  remote_asset_cache populated
                                                              → try_remote_cache_hit can fire
                                                              → executor skipped
                                                              → UCR transferred lender←borrower
```

This is the first empirical validation of the P2P cost savings claim: a borrower node served a task from cache instead of calling its executor, and UCR moved between two independent machines.

---

## Running the proof

### Prerequisites

1. A bootstrap node is running (see `docs/BOOTSTRAP_NODE_DEPLOY.md`)
2. The lender machine has completed at least one improvement cycle:
   ```sh
   # On the lender machine:
   urace run --cycles 1
   ```
3. The borrower machine has `urace` installed and configured

### Run the proof script

```sh
# On the borrower machine:
LENDER_ADDR="<lender_peer_id>@<lender_ip>:<port>" \
BOOTSTRAP_PEER="<bootstrap_peer_id>@<bootstrap_ip>:9090" \
  bash scripts/two_node_external_borrow.sh
```

Expected output:
```
=== URACE external borrow proof ===
  Bootstrap : abc123@203.0.113.1:9090
  Lender    : def456@203.0.113.2:7301

=== Step 1: Connect borrower to bootstrap ===
P2P peers: 1 (port 7301)

=== Step 2: Record pre-cycle UCR balance ===
UCR before: 0

=== Step 3: Run one borrower cycle ===
...

=== Step 4: Assert remote cache hit in telemetry ===
FOUND: remote cache hit event in telemetry

=== Step 5: Final UCR balance ===
UCR before: 0
UCR after : 95000000

PASS: external borrow script completed.
```

### Integration test (CI-ready)

```sh
URACE_BOOTSTRAP_PEER="<bootstrap>" \
URACE_LENDER_NODE="<lender>" \
  cargo test -p urace --test external_borrow -- --ignored
```

The test verifies:
1. `peer_count() >= 1` within 10s of connecting to bootstrap
2. `remote_asset_cache.len() >= 1` within 10s — proves gossip crossed the network boundary

---

## What this enables

Once network genesis is confirmed:

- `WorkMarket::market_clearing_price()` has real bid data to compute medians from (Cycle 13 market intelligence, Sprint 148, now operational)
- `SavingsRecord` with `SavingsSource::LiveMarket` fires for real (Sprint 149)
- Peer reputation scores update from actual borrow outcomes (Sprint 151)
- The 30% cost savings CI floor (`cargo test -p urace -- cost_savings_floor`) is empirically meaningful rather than formula-based

---

## Why this was deferred until after Cycle 19

Network genesis requires a stable binary that an operator is willing to leave running on a VPS. That stability was not achieved until:

- Cycle 8: 1000-cycle stability proof, cycle latency floor, `urace doctor` 0 issues
- Cycle 10: god-file decomposition (safe to modify settlement + executor wiring)
- Cycle 11: persistent Lightning node (bootstrap nodes that also run settlement need this)
- Cycle 15: adversarial security tests (before exposing ports to the internet)

Each of those cycles was a prerequisite for safely operating a public node.
