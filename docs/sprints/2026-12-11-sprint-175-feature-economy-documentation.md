# Sprint 175 — Feature economy documentation

**Date:** 2026-12-11
**Status:** ✅ Done

## Goal

`docs/FEATURE_ECONOMY.md` explains why fragments, sets, and borrow-gated reassembly exist — in plain language a new operator can read in 10 minutes. `README.md` interlinks to it. This is the cycle's accountability document: if the layer cannot be explained simply, it was not designed simply.

## Background

- `README.md` — existing operator-first README (Sprint 116/G75); currently no mention of feature economy
- `docs/QUICKSTART.md` — 3-step guide; feature economy not referenced
- All layer components: Sprints 164–174

## Changes required

### New file: `docs/FEATURE_ECONOMY.md`

Sections:

1. **What is a feature?** — meta-logic descriptor, not code; hashes of interface + acceptance criteria
2. **Why fragments?** — free-rider problem; reconstruction prevention; availability guarantee
3. **How set composition works** — atomic primitives compose into declared-purpose sets; proportional pricing; no god atoms
4. **The borrow economy** — equity → price → proportional distribution → UCR flow
5. **End-to-end flow** — declare → fragment → store in DHT → match → borrow (equity check) → receive reassembly key → reconstruct → use; payment distributes proportionally
6. **CLI reference** — 4 commands with examples: `urace features compose`, `urace features borrow-set`, `urace features fragment-status`, `urace features --query`

### `README.md`

Add "Feature Economy" paragraph under the P2P cost savings section:

```markdown
**Feature Economy**: Capabilities are fragmented across DHT nodes; reconstruction
requires equity acquisition. See [Feature Economy](docs/FEATURE_ECONOMY.md).
```

### `CLAUDE.md`

Add G114–G124 to the Closed gaps table with their sprint numbers and one-line closure descriptions.

## Acceptance criteria

```sh
cargo doc --no-deps
```

`docs/FEATURE_ECONOMY.md` exists and renders via `cargo doc --no-deps` (no broken links in rustdoc). `README.md` contains link to `docs/FEATURE_ECONOMY.md`. `CLAUDE.md` lists G114–G124 as closed.

## What this closes

G125 (feature economy layer undocumented; operators cannot understand or audit it). Documentation written after implementation, by the same author, in the same PR (per the "implement = document same PR" invariant in CLAUDE.md) is the only accountability check that the design is coherent. If a section of `FEATURE_ECONOMY.md` cannot be written simply, that section's implementation requires redesign.

## Dependencies

Sprints 164–174
