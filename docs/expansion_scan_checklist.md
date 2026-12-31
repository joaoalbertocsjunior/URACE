# Expansion-Control Scan — Pre-push Checklist

38 axes. Scan EVERY open PR + run as the last pre-push gate. Any axis
flagged `?` or `fail` blocks the push until resolved or justified in the
PR body.

Owner: planner (critic-mode, highly critical). Source of discipline:
`feedback_critic_planner_discipline.md` in Claude auto-memory.

## How to use

For each axis, mark `pass`, `fail`, or `n/a` with one-line rationale.
An axis marked `?` means the author did not know the answer at write
time — resolve before push.

## Axes

### Scope + reversibility
1. **trigger** — what event causes this code to run; is the trigger authorized and gated?
2. **cost** — compute + UCR + human-review cost of the new path; within envelope?
3. **reversibility** — rollback path exists and is tested?
4. **blast-radius** — files/crates/binaries affected; is the surface minimal?
5. **cache-coherence** — new state kept in sync with existing caches / indexes?
6. **yield** — expected value vs expected cost; positive ratio?
7. **time** — wall-time envelope respected (no regressions > 5%)?
8. **precedent** — existing idiom followed, or deliberate deviation documented?

### Authority + locality
9. **authority** — every new PEP routes through `urace-authority::resolve`?
10. **locality** — change lives in the owner crate (no cross-crate ownership drift)?
11. **observability** — tracing + Prometheus counter + no bare `.unwrap()` on hot paths?
12. **composability** — new API composes cleanly with existing types (no bespoke alt-paths)?

### Determinism + fairness
13. **determinism** — no `thread_rng`, no wall-clock, no float on protocol paths?
14. **fairness** — borrow quality+savings guarantee respected; FairQuote 17-axis parity preserved?
15. **attack-surface** — new input boundary validated + rate-limited + replay-guarded?
16. **backward-compat** — serialized types bumped `version: u32` if schema changed?

### Migration + dependency
17. **migration** — if state schema changed, migration path exists (forward-compat ignores unknown)?
18. **dependency** — no new transitive risk (RUSTSEC check clean)?
19. **staffing** — change understandable by 1 reviewer without the author in the room?
20. **docs** — §62z: no doc without implementation; no feature, flag, or command undocumented?

### Conformance + governance
21. **conformance** — spec clauses updated; vectors added under `/conformance/vectors/<name>/`?
22. **governance** — if constitutional/economics-touching: bicameral upgrade clause satisfied?
23. **economic** — mint gate `score_delta > 0`; burn-on-redemption invariant preserved?
24. **privacy** — secrets zeroized, logs redacted, PII at boundary only?

### Legal + replay
25. **legal** — license + DCO signed; third-party code attributed?
26. **replay** — HMAC-chained audit event emitted; byte-identical replay still holds?
27. **adversarial** — stacked-attack scenario reasoned through; combined-case terminates?
28. **scope-of-effect** — effects traced through full call graph (cross-crate invariants intact)?

### Rollout + telemetry
29. **default-on/off** — new feature default-off unless explicitly discussed?
30. **telemetry-cost** — Prometheus label cardinality bounded + enumerated?
31. **three-path** — in-P2P × out-of-P2P × combined paths all pass; no path strictly worse?
32. **lifecycle-slot** — change slots into one of 11 lifecycle stages (Intent → Plan → … → Upgrade)?

### Host + growth
33. **host-envelope** — RAM + CPU + disk within the Core-2-Duo-safe caps declared in global CLAUDE.md?
34. **test-growth** — new tests sub-linear in runtime AND growth (TestGrowthGate 1.2 tolerance)?
35. **supply-chain** — cargo-deny + cargo-audit green; new deps have owner + expiry?
36. **refactor-noise** — diff limited to the task scope; no unrelated reformat?

### Lifecycle completeness
37. **idempotency** — ledger + settlement writes idempotent by `(op_id, epoch)`?
38. **shutdown** — SIGINT/SIGTERM drain path still correct (30 s + fsync audit)?

## Pre-push gate

Run this checklist against the current branch's diff before any
`git push`. If three or more axes are `fail` OR a single sensitive-path
axis (authority / crypto / settlement / custody / upgrade / governance)
is `fail`, do NOT push. Open the PR, resolve, re-run.

## Pointer

- `feedback_critic_planner_discipline.md` — full rationale and the
  18-lane × 10-drill critic matrix that produced these 38 axes.
- `CLAUDE.md` (root) — hard invariants referenced here.
