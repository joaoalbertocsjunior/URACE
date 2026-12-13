# Sprint 200 — Cycle 20 CI Gate

**Date:** 2026-12-13
**Cycle:** 20 — Real Network Genesis
**Closes:** G150

---

## Problem

The Cycle 20 proofs (bootstrap node startup, DNS seed validation, external borrow) are not in `release-gate.yml`. Without CI enforcement, a future change could silently break the bootstrap path.

## What to build

### New jobs in `release-gate.yml`

```yaml
# Always runs — no live infra required
network-genesis-bootstrap:
  name: Bootstrap node unit proof
  runs-on: ubuntu-latest
  steps:
    - uses: actions/checkout@v4
    - uses: dtolnay/rust-toolchain@stable
    - run: cargo test -p urace -- bootstrap_node_starts_and_accepts_peers

# Advisory — runs when DNS secret is present
network-genesis-dns-seed:
  name: DNS seed live validation (advisory)
  runs-on: ubuntu-latest
  if: ${{ secrets.URACE_DNS_SEED != '' }}
  steps:
    - uses: actions/checkout@v4
    - uses: dtolnay/rust-toolchain@stable
    - run: >
        URACE_DNS_SEED=${{ secrets.URACE_DNS_SEED }}
        cargo test -p urace-p2p --test dns_seed_live -- --ignored

# Advisory — runs when live lender + bootstrap are available
network-genesis-external-borrow:
  name: External peer borrow proof (advisory)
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

# Hard gate — always runs; depends on non-advisory jobs
cycle-20-gate:
  name: Cycle 20 gate
  needs:
    - unit
    - tier1
    - tier2
    - tier3
    - network-genesis-bootstrap
  runs-on: ubuntu-latest
  steps:
    - run: echo "Cycle 20 gate green"
```

### PROGRESS.md + CLAUDE.md update

Mark all Cycle 20 sprints (197–200) Done and add G147–G150 to closed gaps in CLAUDE.md.

## Proof

GitHub Actions run shows `cycle-20-gate` green with `network-genesis-bootstrap` passing.

## Files

- `.github/workflows/release-gate.yml` — 4 new jobs
- `CLAUDE.md` — G147–G150 added to closed gaps; Cycle 20 release gate row added
- `PROGRESS.md` — Sprints 197–200 all Done; Cycle 20 ✅ Complete
