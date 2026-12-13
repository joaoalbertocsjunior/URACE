# Sprint 199 — First Real External Peer Borrow Proof

**Date:** 2026-12-13
**Cycle:** 20 — Real Network Genesis
**Closes:** G149

---

## Problem

The cross-node borrow path (gossip → remote gossip-cache lookup in `work_dispatch.rs` Step 0b → `try_remote_cache_hit`) is proven in-process (Sprint 109) but never between separate machines over real transport. The first time real UCR transfers cross machine boundaries is a qualitative milestone: the network effect only exists once this happens.

## What to build

### 1. `scripts/two_node_external_borrow.sh`

Human-runnable proof script requiring two separate machines (or two VMs):

```sh
#!/usr/bin/env bash
# Usage: run this script on the BORROWER machine.
# LENDER_ADDR and BOOTSTRAP_PEER must be set.
# The LENDER must have already run: urace run --cycles 1

set -euo pipefail

LENDER_ADDR="${LENDER_ADDR:?set LENDER_ADDR=<lender multiaddr>}"
BOOTSTRAP_PEER="${BOOTSTRAP_PEER:?set BOOTSTRAP_PEER=<bootstrap multiaddr>}"

echo "=== Step 1: Connect borrower to bootstrap ==="
export URACE_BOOTSTRAP_PEERS="$BOOTSTRAP_PEER"
urace network peers   # should show lender via bootstrap relay

echo "=== Step 2: Run one borrower cycle ==="
BEFORE=$(urace status --json | jq '.ucr_balance')
urace run --cycles 1

echo "=== Step 3: Assert borrow happened ==="
urace telemetry --tail 10 | grep -q "RemoteCacheHit" || { echo "FAIL: no RemoteCacheHit event"; exit 1; }

AFTER=$(urace status --json | jq '.ucr_balance')
echo "UCR before: $BEFORE  after: $AFTER"
echo "PASS: external borrow completed"
```

### 2. `urace-p2p/tests/external_borrow.rs` — `#[ignore]` integration test

```rust
#[test]
#[ignore] // requires URACE_BOOTSTRAP_PEER + URACE_LENDER_NODE env vars
fn two_node_external_borrow_transfers_ucr() {
    // Borrower node: connect via bootstrap, dispatch one cycle, assert RemoteCacheHit
    // Lender node: must be pre-warmed with one registered feature (run separately)
    // This test only runs the borrower side and asserts the event stream
    ...
}
```

### 3. Advisory CI job in `release-gate.yml`

```yaml
external-borrow-proof:
  name: External peer borrow proof
  runs-on: ubuntu-latest
  if: ${{ secrets.URACE_BOOTSTRAP_PEER != '' && secrets.URACE_LENDER_NODE != '' }}
  steps:
    - uses: actions/checkout@v4
    - uses: dtolnay/rust-toolchain@stable
    - run: cargo build -p urace --release
    - run: |
        URACE_BOOTSTRAP_PEER=${{ secrets.URACE_BOOTSTRAP_PEER }} \
        URACE_LENDER_NODE=${{ secrets.URACE_LENDER_NODE }} \
        bash scripts/two_node_external_borrow.sh
```

### 4. `docs/NETWORK_GENESIS.md`

Documents what this proof establishes: first real UCR transfer cross-machine, first empirical validation of the P2P savings claim.

## Proof

```sh
# On lender machine (run first, once):
urace run --cycles 1

# On borrower machine:
LENDER_ADDR=... BOOTSTRAP_PEER=... bash scripts/two_node_external_borrow.sh
# → "PASS: external borrow completed"
```

## Files

- `scripts/two_node_external_borrow.sh` — new
- `core/crates/urace-p2p/tests/external_borrow.rs` — new
- `docs/NETWORK_GENESIS.md` — new
- `.github/workflows/release-gate.yml` — advisory job
- `CLAUDE.md` — G149 added
- `PROGRESS.md` — Sprint 199 Done
