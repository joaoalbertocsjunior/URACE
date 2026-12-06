# Sprint 113 — Cycle 4 CI gate: full_value_chain_smoke in release-gate + docs update

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

After Sprints 107–112 close the three hard proof gaps, consolidate the new test gates into `release-gate.yml`, update CLAUDE.md with the new tier commands, and document the three gaps as closed in PROGRESS.md.

## Changes required

- Add `full_value_chain_smoke` to `release-gate.yml` Tier 1 step.
- Add `two_node_gossip_borrow_cycle` to `release-gate.yml` Tier 2 step.
- Update CLAUDE.md release gates table with both new commands and timeouts.
- Link `docs/REAL_EXECUTOR.md` and `docs/SETTLEMENT_LIVE_TEST.md` from CLAUDE.md Known Gaps section.
- Update PROGRESS.md Cycle 4 as complete.

## Acceptance criteria

```sh
cargo test -p urace --features test-utils,openhands -- full_value_chain_smoke
cargo test -p urace --features test-utils,openhands,full_p2p_test -- two_node_gossip_borrow_cycle
```

Both pass. `release-gate.yml` runs all gates green.

## Dependencies

Sprints 107–112 all complete.
