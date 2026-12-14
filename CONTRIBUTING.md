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

If the build fails, run `bash scripts/dev-setup.sh` — it checks your environment and prints what's missing.

> Always use `-j1`. The build host is memory-constrained and will OOM without it.

---

## 2. Understand the codebase

URACE is a 35-crate Rust workspace. The full dependency map is in [docs/urace_crate_deps.txt](docs/urace_crate_deps.txt).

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
- [ ] No protocol constant duplicated — always import from its authoritative crate (see [docs/urace_crate_deps.txt](docs/urace_crate_deps.txt))
- [ ] New behavior has at least one test
- [ ] `cargo test --workspace -j1` passes locally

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
