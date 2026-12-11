# Sprint 132 — Refactor verification and file size CI gate

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Lock Cycle 10 (Structural Refactoring) by verifying that all extraction refactorings (Sprints 128–131) meet their line-count targets and introducing a CI gate to prevent future file bloat.

## Background

Sprints 128–131 aim to reduce three critical files: `runtime_loop/mod.rs` (3,588 → 1,200 lines), `work_dispatch.rs` (1,280 → 900 lines), and `main.rs` (1,986 → 400 lines). Without a gate, these targets are advisory only and can silently regress.

## Changes required

### `scripts/check_file_sizes.sh` (new, executable)

Script defines a `check(file, max)` function: reads `wc -l`, prints `OK` or `FAIL`, exits non-zero on any failure. Checks the three target files against their limits and asserts the three new extracted modules (`loop_context.rs`, `p2p_dispatch.rs`, `cli_runtime.rs`) exist.

### `.github/workflows/release-gate.yml`

Add `file-size-gate` job (needs `cargo-build`, `cargo-test`) running `bash scripts/check_file_sizes.sh`, and `clippy-refactor` job running `cargo clippy -p urace -- --deny warnings`. Add a `cycle-10-gate` job requiring both.

### `CLAUDE.md`

Document gaps G87–G91 as closed in the same PR.

## Acceptance criteria

```sh
bash scripts/check_file_sizes.sh   # expect exit 0
wc -l core/crates/urace/src/runtime_loop/mod.rs           # ≤ 1200
wc -l core/crates/urace/src/runtime_loop/work_dispatch.rs # ≤ 900
wc -l core/crates/urace/src/main.rs                       # ≤ 400
cargo test --workspace
cargo clippy --workspace
yamllint .github/workflows/release-gate.yml
```

## Why this is not a rabbit hole

Cycle 10 is four extractions in sequence. Without a verification sprint, dead-code warnings, broken re-exports, or silently changed module visibility could accumulate undetected. The file-size gate also prevents the files from growing back as new features are added — it encodes the architecture decision in CI.

## Dependencies

Requires all Sprints 128–131 to be complete. Requires bash for the verification script.
