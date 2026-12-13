# Sprint 189 — Cycle 18 CI gate

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

Add Cycle 18 jobs to `.github/workflows/release-gate.yml` so that the UX wiring proofs are enforced on every push. Four new jobs: `ux-daemon-mutations` (cli_daemon_mutations tests), `ux-live-events` (tui_live_events + web_live tests), `ux-cli-help` (cli_help_authority tests), `cycle-18-gate` (requires all three to pass). All timeout-bounded at 5 minutes. Update CLAUDE.md closed-gaps table for G134–G138.

## Background

- `.github/workflows/release-gate.yml` — existing CI gate; last updated in Sprint 183 for Cycle 17
- `CLAUDE.md` — closed-gaps table; G134–G138 not yet listed
- Tests from Sprints 184–188: `cli_daemon_mutations`, `work_market_cli`, `tui_live_events`, `web_live`, `cli_help_authority`

## Changes required

### `.github/workflows/release-gate.yml`

Add four jobs after the existing `cycle-17-gate` entry:

**`ux-daemon-mutations`** (timeout 5 min):
```yaml
run: |
  cargo test -p urace --test cli_daemon_mutations
  cargo test -p urace --test work_market_cli -- work_list_returns_live_queue
```

**`ux-live-events`** (timeout 5 min, needs `ux-daemon-mutations`):
```yaml
run: |
  cargo test -p urace --test tui_live_events
  cargo test -p urace --test web_live
```

**`ux-cli-help`** (timeout 5 min):
```yaml
run: |
  cargo test -p urace --test cli_help_authority
```

**`cycle-18-gate`** (needs `ux-daemon-mutations`, `ux-live-events`, `ux-cli-help`):
```yaml
run: echo "Cycle 18 gate passed"
```

### `CLAUDE.md`

Add G134–G138 to the Closed gaps table with their sprint numbers and one-line closure descriptions. Each row follows the existing pattern: gap ID, location, closure description.

## Acceptance criteria

```sh
# All four new CI jobs pass in release-gate.yml:
# ux-daemon-mutations, ux-live-events, ux-cli-help, cycle-18-gate
```

## What this closes

G139 — Cycle 18 is not in the CI release gate; UX wiring proofs (daemon mutations, live events, CLI help authority) are not enforced on push.

## Dependencies

Sprints 184–188
