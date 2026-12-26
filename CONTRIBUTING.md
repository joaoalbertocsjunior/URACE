# Contributing to URACE

Welcome. This guide gets you from zero to your first merged PR.

---

## 1. Get the code running

```sh
git clone https://github.com/joaoalbertocsjunior/URACE.git
cd URACE/core
cargo build -j1
cargo test --lib -j1
```

If the build fails, check that `rustup`, `cargo`, and `git` are installed and up to date.

> Always use `-j1`. The build host is memory-constrained and will OOM without it.

---

## 2. Understand the codebase

URACE is a 35-crate Rust workspace. The full dependency graph (Mermaid DAG) is in [docs/urace_crate_deps.md](docs/urace_crate_deps.md).

The three most-depended-on crates — everything flows through them:

| Crate | What it owns |
|-------|-------------|
| `urace-ledger` | HMAC-chained ledger, token unit, peer cap |
| `urace-authority` | §62z governance gate — no action bypasses this |
| `urace-types` | Shared data types across the workspace |

The runtime entry point is `core/crates/urace/src/runtime_loop.rs`.

---

## 3. One rule you must not break

**§62z — never document without implementing.**

If you add a doc section, flag, command, or behavior description, the implementation must ship in the same PR. No placeholders, no "coming soon".

---

## 4. Make your change

- Branch from `main`.
- One logical change per PR — don't bundle unrelated fixes.
- Sign every commit with DCO:

```sh
git commit -s -m "feat: your change"
```

PR title format: `type: short description`
Types: `feat` `fix` `docs` `refactor` `test` `chore`

---

## 5. Test before opening a PR

```sh
cd core

# Minimum bar — must pass
cargo test --lib -j1

# Full suite — required before opening a PR
cargo test --workspace -j1
```

No green CI = no merge.

---

## 6. PR checklist

- [ ] Implementation and docs ship together (§62z)
- [ ] No protocol constant duplicated — always import from its authoritative crate (see [docs/urace_crate_deps.md](docs/urace_crate_deps.md))
- [ ] New behavior has at least one test
- [ ] New tests obey the runtime-hygiene rule (see below)
- [ ] `cargo test --workspace -j1` passes locally

---

## 6a. Test runtime hygiene

**New tests must grow test-suite runtime sub-linearly in lines of code added — linear only when sub-linear is impossible, never super-linear.**

Concretely, for the diff in a single PR:

```
runtime_growth_ratio = Δsuite_runtime_ms / baseline_suite_runtime_ms
loc_growth_ratio     = Δtest_loc         / baseline_test_loc

growth_slope = runtime_growth_ratio / loc_growth_ratio
```

- `growth_slope ≤ 1.0` — Pass (sub-linear or linear).
- `1.0 < growth_slope ≤ 1.2` — Pass (noise tolerance).
- `growth_slope > 1.2` — Fail. Split the test, replace loops with property shrinking, mock the slow dep, or motivate the exception in the PR body.

Existing tests are grandfathered — the gate measures deltas, not absolute values. Shrinking LOC or runtime always passes. Enforcement is implemented in `urace-executor/src/test_growth_gate.rs` (`TestGrowthGate`) — a sibling of the existing `BenchmarkGate`.

---

## Hard invariants (do not break these)

**Authority gate.** Every operation resolves through `urace_authority::resolve()` or `resolve_with_budget()`. Never dispatch an executor without `AUTONOMOUSLY_AUTHORIZED`. The phrases `override authority`, `bypass authority`, `ignore authority` are hard-rejected.

**Append-only ledger.** JSONL ledger rows are never deleted or mutated after write. All writes go through HMAC-chained append in `journal.rs`.

**Mint gate.** UCR tokens mint only when `score_delta > 0`. Never call the mint path without a passing APS score.

**RegistrationTimeLock.** Call `CartelGuard::register_chunk()` on registration and `withdraw_chunk()` on withdrawal — omitting either reopens a timing evasion.

**Settlement fingerprint.** `SettlementConfigGuard` persists a hash of the active rail; a mismatch on startup is fatal. Never auto-delete the fingerprint file.

**No silent swallowing.** Bare `unwrap()` / `expect()` without context is forbidden in financial, signing, and authority paths.

---

## Where constants live

Never duplicate a protocol constant. Always import from the authoritative crate.

| Concern | Authoritative crate |
|---------|---------------------|
| Token unit (`UNIT`), peer cap | `urace-ledger` |
| Protocol version, authority policy | `urace-authority` |
| Quality thresholds, APS scoring | `urace-economics` |
| All operator-configurable values | `urace-config` |

---

## Adding a new command

1. Add the handler in `core/crates/urace/src/cli/` and register it in the top-level dispatcher.
2. Document it in `docs/` in the same PR (§62z).
3. Add at least one test.

---

## Reporting a security issue

Do not open a public issue. See [SECURITY.md](SECURITY.md).

---

## License

By contributing you agree your work is licensed under [Apache 2.0](LICENSES/Apache-2.0.txt).
