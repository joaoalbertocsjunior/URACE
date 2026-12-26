# urace-project-work

## Role
Spec trial verification, project work governance, runtime regression guard.

## Entry points
- src/lib.rs — exports.
- src/project_work.rs — project-work governance entry.
- src/spec_trial.rs — spec trial verification.
- src/runtime_regression_guard.rs — regression guard check.

## Local commands
cd core && cargo build -p urace-project-work -j1
cd core && cargo test --lib -p urace-project-work -j1

## Pitfalls
- Spec trials must terminate in a pass/fail verdict; never leave a trial in an indeterminate state — downstream gates assume closure.
- Regression guard is a gate, not a report; a failing guard must block the activation path, not just log.
- Depends on urace-qualification and urace-economics; keep this one-way.
