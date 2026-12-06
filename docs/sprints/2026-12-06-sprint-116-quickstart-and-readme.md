# Sprint 116 — QUICKSTART.md and README operator-first rewrite

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

A new user cloning this repo has no fast path to seeing URACE work. The README leads with architecture. `docs/` is a spec. `scripts/demo.sh` (Sprint 112) exists but is not referenced from anywhere obvious. This sprint adds `docs/QUICKSTART.md` with a 3-step path to a working run, and rewrites the README lead section to state the value proposition before the architecture.

## Changes required

### `docs/QUICKSTART.md` (new)

Three sections:
1. **Zero-config demo** — `cargo build && bash scripts/demo.sh`. Works with no API keys. Shows cache-hit savings.
2. **Single-node with real executor** — `ANTHROPIC_API_KEY=... bash scripts/real_executor_test.sh`. Requires OpenHands running locally.
3. **What to look for** — explains the output: improvements completed, UCR earned, cache hits on second run.

### `README.md` lead section rewrite

Current: begins with governance model and §62z specification.
Target: lead with the value claim in 3 sentences, then 3-step quickstart reference, then architecture below the fold.

Value claim (3 sentences):
> URACE is a P2P runtime for autonomous product improvement. AI agents recursively improve your codebase, then publish their results to a peer network. Future requests borrow from cached peer results instead of re-running the AI, making each improvement verifiably cheaper than a direct API call.

No new functionality — documentation only.

## Acceptance criteria

`docs/QUICKSTART.md` exists. `README.md` first 20 lines state the value proposition and reference `docs/QUICKSTART.md`. `bash scripts/demo.sh` runs and completes without error (using path in quickstart).

## Dependencies

Sprint 111 (real_executor_test.sh), Sprint 112 (demo.sh)
