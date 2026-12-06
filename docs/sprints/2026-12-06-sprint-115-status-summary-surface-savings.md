# Sprint 115 — urace status: surface cache hits, savings %, and improvement loop stats

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

`urace status --full` currently shows feature index entries and cycle health. It does not surface the numbers that prove URACE's value proposition to an operator: total improvements completed, goals requeued, cache hits, and savings %. These metrics exist in `P2PRoutingCounters`, `savings_*.jsonl`, and the goal store. This sprint surfaces them in `urace status`.

## Background

- `P2PRoutingCounters.cache_hits` — in-memory, reset on restart.
- `state/savings_*.jsonl` — per-call records with `"cache_hit": true/false`.
- `goal_store` — has total completed, total requeued counts via `goals_by_status`.
- `credit_journal.jsonl` — mint event count gives UCR earned.

None of these are displayed in `urace status --full`.

## Changes required

In `handle_status()` (`main.rs`):
- Read `savings_*.jsonl` and report: total calls, cache hits, savings % (cache hits / total).
- Read `goal_store.goals_by_status()` and report: completed, requeued, cancelled.
- Read `credit_journal.jsonl` mint count and report UCR earned.
- Format as a 6-line "Improvement loop" summary block above the existing feature index output.

No new state files — read existing ones.

## Acceptance criteria

```sh
urace run --cycles 5 && urace status --full
```

Output includes:
```
Improvement loop:
  Goals completed:   N
  Goals requeued:    N
  Cache hits:        N  (N%)
  UCR earned:        N
```

```sh
cargo test --workspace
```

Green. No new tests needed — the CLI output is the acceptance.

## Dependencies

Sprint 55 (savings records), Sprint 93 (feature index), Sprint 100 (safe mode run)
