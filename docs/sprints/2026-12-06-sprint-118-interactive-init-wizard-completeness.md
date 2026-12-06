# Sprint 118 — Interactive init wizard completeness audit

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

`urace init` has an `interactive-init` feature-gated wizard (`main.rs:1533`, `run_interactive_wizard`). It is not compiled in by default. A new operator who runs `urace init` without `--non-interactive` gets the flag-defaults path with no guidance. This sprint enables the interactive wizard by default and audits it against the `urace doctor` checklist so that after `init`, `doctor` reports zero issues.

## Background

- `run_interactive_wizard()` exists in `main.rs` behind `#[cfg(feature = "interactive-init")]`.
- `handle_doctor()` checks: config exists, `auto_goals.enabled`, AI provider key, executor URL, settlement rail, settlement fingerprint.
- After running `urace init` non-interactively with no flags, `urace doctor` currently reports 2–3 issues (no executor URL, no AI key).
- The wizard already asks about executor URL and API key; it may not set `auto_goals.enabled` or warn about settlement.

## Changes required

- Move `interactive-init` feature into the default feature set so `cargo build` includes the wizard.
- Audit `run_interactive_wizard()` questions against `handle_doctor()` checks — ensure wizard covers every doctor check.
- After wizard completes, automatically run `handle_doctor()` and print results so the operator sees their setup status immediately.
- If `urace doctor` would report 0 issues after `init`, print: `[ok] Setup complete. Run: urace run --safe`.

## Acceptance criteria

```sh
# Non-interactive path with all required flags:
urace init --executor-url http://localhost:3000 --non-interactive
urace doctor
# → 0 issues (assuming ANTHROPIC_API_KEY is set)

cargo test --workspace
```

Green.

## Dependencies

Sprint 56 (executor first-run path), Sprint 103 (actionable error messages)
