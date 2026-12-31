# 08 — Conformance — DRAFT

Normative source: future `/conformance/` top-level (Phase 10 layout migration). Current reference implementation: `core/crates/urace-conformance/`.

## 8.1 Clause index

An implementation **MUST** map each test to a spec clause. The clause identifier format is `<doc>.<section>` — e.g. `01.9` is the Intent ledger clause in `01-intake.md`.

## 8.2 Required test categories

- **Functional** — every clause marked **MUST** needs ≥ 1 passing test per implementation.
- **Fail-closed** — every gate / rejection path needs a test proving the failure mode is a typed error, not a silent success.
- **Determinism** — every protocol-path serialization is byte-identical across replays and across independent implementations given the same inputs.
- **Idempotency** — every settlement / ledger write path survives `(op_id, epoch)` duplicate submission without double-effect.
- **Replay** — HMAC-chained journals (`urace-intake::audit_journal`, `urace-ledger`) replay byte-identical from genesis.
- **Edge-defense** — every trust boundary rejects over-budget, replayed, or malformed inputs.
- **Cost harness** — cost-qualification tests exercise multi-party payout, recompute baseline after Phase 7 (clause 4.19).

## 8.3 Reference suite (Phase 0d)

The URACE reference implementation ships 232 library tests + 9 stacked-attack soak scenarios in `urace-intake`. A compliant implementation **MUST** either (a) import these clauses into its own suite, or (b) demonstrate equivalent coverage with a clause-indexed mapping.

## 8.4 Phase 7 cost-qualification

The cost-qualification harness **MUST** exercise the Phase 7 payout model. Baseline **MUST** be recomputed after the payout split lands. Pre-Phase-7 baselines are invalid once Rule F ships.

## 8.5 TLA+ / property model

Clause 1.22 defines a TLA+-style `ModelState` + `step` + property fuzzer. Implementations **SHOULD** reuse this model to prove their pipeline-shape conforms (fail-closed, dedup, TTL-monotone, admitted-count monotone, terminal-closure). This is a conformance target, not an implementation requirement.
