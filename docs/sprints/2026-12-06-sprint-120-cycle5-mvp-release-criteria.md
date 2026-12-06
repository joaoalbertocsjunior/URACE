# Sprint 120 — Cycle 5 MVP release criteria: all tiers green, three gaps documented closed

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

Confirm that after Sprints 114–119, URACE satisfies all MVP release criteria: stable loop, operator-friendly onboarding, demo-able value proposition, and all CI tiers passing. This sprint updates the release gate, marks Cycle 5 complete in PROGRESS.md, and states the three hard gaps from the Sprint 106 reassessment as closed.

## Changes required

### `.github/workflows/release-gate.yml`

Add to Tier 3:
- `stability_1000_cycles` (Sprint 114)
- `cycle_latency_under_ceiling` (Sprint 117)

### CLAUDE.md

Update release gates table with Tier 3 additions.

Add a "Gap closure log" section listing:
- Gap A (gossip-cache dispatch): closed in Sprint 107
- Gap B (full value chain proof): closed in Sprint 108
- Gap C (settlement proof path): closed in Sprint 110
- Gap D (real executor runbook): closed in Sprint 111

### PROGRESS.md

Mark Cycle 5 complete. Add "Post-MVP / Deferred" section (see below).

## MVP completion criteria

All of the following must be true:
1. `release-gate.yml` all tiers green (including Sprint 108, 109, 114, 117 additions).
2. `bash scripts/demo.sh` completes and shows cache hits on second run.
3. `docs/QUICKSTART.md` exists with accurate 3-step path.
4. `urace doctor` reports 0 issues after `urace init --executor-url ... --non-interactive`.
5. The three hard gaps from the reassessment are documented as closed.

## Acceptance criteria

```sh
gh workflow run release-gate.yml
```

All steps pass. PROGRESS.md shows Cycle 5 complete.

## Dependencies

Sprints 113–119 all complete.
