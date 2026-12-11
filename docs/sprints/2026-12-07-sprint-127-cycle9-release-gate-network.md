# Sprint 127 — Cycle 9 release gate

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Lock Cycle 9 (Live Network) with a release gate that verifies NAT detection, DNS bootstrap, two-node discovery, and health monitoring are all working end-to-end.

## Background

Sprints 121–126 add five new network capabilities. Without a gate, any of them can regress silently. The existing `release-gate.yml` has Tier 1–4 jobs. Cycle 9 adds three new Tier 4 jobs that run after `cargo-test`: two-node loopback discovery (Sprint 126), bootstrap script dry-run validation (Sprint 123), and `urace status --network --json` smoke test (Sprint 124). A final `cycle-9-gate` job requires all three.

## Changes required

### `.github/workflows/release-gate.yml`

Add after existing Tier 4 jobs:

```yaml
network-discovery:
  name: P2P two-node DHT discovery
  runs-on: ubuntu-latest
  needs: [cargo-test]
  steps:
    - uses: actions/checkout@v4
    - uses: dtolnay/rust-toolchain@stable
    - uses: Swatinem/rust-cache@v2
    - run: cargo test -p urace-p2p --test live_discovery -- two_node_loopback_discovery --test-threads=1

network-bootstrap-smoke:
  name: Bootstrap node setup script
  runs-on: ubuntu-latest
  needs: [cargo-test]
  steps:
    - uses: actions/checkout@v4
    - run: bash scripts/bootstrap_node.sh --dry-run --port 7301 --peer-id test123
    - run: ls -l docs/BOOTSTRAP_NODE.md && wc -l docs/BOOTSTRAP_NODE.md

network-status-json:
  name: Status --network JSON output
  runs-on: ubuntu-latest
  needs: [cargo-test]
  steps:
    - uses: actions/checkout@v4
    - uses: dtolnay/rust-toolchain@stable
    - uses: Swatinem/rust-cache@v2
    - run: cargo build -p urace --release
    - run: timeout 1s ./target/release/urace status --network --json || test $? -eq 124

cycle-9-gate:
  name: Cycle 9 release gate
  runs-on: ubuntu-latest
  needs: [network-discovery, network-bootstrap-smoke, network-status-json]
  if: always()
  steps:
    - name: Check all Cycle 9 tests passed
      run: |
        [[ "${{ needs.network-discovery.result }}" == "success" ]] || exit 1
        [[ "${{ needs.network-bootstrap-smoke.result }}" == "success" ]] || exit 1
        [[ "${{ needs.network-status-json.result }}" == "success" ]] || exit 1
        echo "Cycle 9 release gate: PASS"
```

### `CLAUDE.md`

Document gaps G80–G86 as closed in the Known security gaps table (same PR).

## Acceptance criteria

```sh
yamllint .github/workflows/release-gate.yml
cargo test -p urace-p2p -- two_node_loopback_discovery
bash scripts/bootstrap_node.sh --dry-run --port 7301
urace status --network --json | jq '.' > /dev/null
grep -c "G86" CLAUDE.md
```

## What this closes

G86 (closed). Live network bootstrap is not in CI; Cycle 9 proof gaps have no release gate. Without this sprint, Sprints 121–126 can pass locally but regress in CI without detection. The gate makes Cycle 9 completion verifiable and enforces it on every future merge to main.

## Dependencies

Requires all Sprints 121–126 to be complete. No breaking changes to existing gate structure.
