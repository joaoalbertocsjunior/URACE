# Sprint 196 — Cycle 19 CI gate

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

Add Cycle 19 jobs to `.github/workflows/release-gate.yml` so that the EVM and Lightning production rail proofs are gated on CI. Four new jobs: `lightning-proof` (env-gated, runs with `STRIKE_API_KEY` CI secret), `evm-proof` (env-gated, runs with `EVM_RPC_URL` + `EVM_DEPLOYER_KEY` CI secrets), `settlement-adversarial` (no env gate — mock-based, always runs), `cycle-19-gate` (requires `settlement-adversarial`; env-gated jobs are advisory-only). Update CLAUDE.md closed-gaps table for G140–G145. Update the Post-MVP / Deferred table to remove the EVM/Lightning entries that are now planned and closed.

## Background

- `.github/workflows/release-gate.yml` — existing CI gate; last updated in Sprint 189 for Cycle 18
- `CLAUDE.md` — closed-gaps table; G140–G145 not yet listed; Post-MVP table still contains "EVM/Polygon live settlement" entry
- Tests from Sprints 190–195: `lightning_testnet`, `lightning_e2e_full`, `evm_deploy`, `evm_production`, `settle_configure`, `settlement_combined_proof`

## Changes required

### `.github/workflows/release-gate.yml`

Add four jobs after the existing `cycle-18-gate` entry:

**`lightning-proof`** (timeout 5 min, env-gated via CI secret):
```yaml
if: ${{ secrets.STRIKE_API_KEY != '' }}
env:
  STRIKE_API_KEY: ${{ secrets.STRIKE_API_KEY }}
run: |
  cargo test -p urace-settlement --test lightning_testnet
  cargo test -p urace-settlement --test lightning_e2e_full
```

**`evm-proof`** (timeout 5 min, env-gated via CI secrets):
```yaml
if: ${{ secrets.EVM_RPC_URL != '' }}
env:
  EVM_RPC_URL: ${{ secrets.EVM_RPC_URL }}
  EVM_DEPLOYER_KEY: ${{ secrets.EVM_DEPLOYER_KEY }}
run: |
  cargo test -p urace-settlement --test evm_deploy
```

**`settlement-adversarial`** (timeout 5 min, no env gate):
```yaml
run: |
  cargo test -p urace-settlement --test evm_production
  cargo test -p urace --test settle_configure
  cargo test -p urace --test settlement_combined_proof
```

**`cycle-19-gate`** (needs `settlement-adversarial`; `lightning-proof` and `evm-proof` are advisory):
```yaml
needs: [settlement-adversarial]
run: echo "Cycle 19 gate passed"
```

### `CLAUDE.md`

Add G140–G145 to the Closed gaps table with their sprint numbers and one-line closure descriptions.

Remove from the Post-MVP / Deferred table: the `—` row for `EVM/Polygon live settlement` (now closed in Cycle 19). Update the note on the Lightning entry if present.

## Acceptance criteria

```sh
# settlement-adversarial and cycle-19-gate jobs pass unconditionally.
# lightning-proof and evm-proof pass when secrets are present.
```

## What this closes

G146 — Cycle 19 is not in the CI release gate; EVM and Lightning production rail proofs are not enforced on push, and the settlement adversarial proof has no CI gate.

## Dependencies

Sprints 190–195
