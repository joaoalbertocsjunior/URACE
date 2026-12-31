# urace-context

## Role
Signed, revocable, byte-budgeted context layer injected into every executor
prompt. Four scopes: Node / Product / Module / Overlay. Produces a deterministic
byte stream bound into `urace-goals::PlanContext` via digest fields and
mid-flight verified by the drift detector.

## Entry points
- src/lib.rs — module surface
- src/loader.rs — on-disk → signed layer; Ed25519 verify via `urace-authority`
- src/canonical.rs — length-prefix canonical bytes (determinism anchor)
- src/sanitizer.rs — reserved-phrase rejection + invisible-char strip
- src/budget.rs — per-scope + aggregate byte budgets (hard-fail at load)
- src/prompt.rs — assemble `<<urace.ctx.*>>` sections + concat digest
- src/revisions.rs — HMAC-chained revision ledger
- src/drift.rs — mid-flight drift detector + bonded bridge (Drift #E)
- src/metrics.rs — counter snapshot for ContextMetrics

## Local commands
cd core && cargo build -p urace-context -j1
cd core && cargo test --lib -p urace-context -j1

## Owned invariants
- Bonded-context mirror: `resolve_context_drift_bonded` posts to
  `urace-economics::DriftBondLedger` for `RequireBond` verdicts; Clean / Warn
  pass through; Deny hard-blocks; hard-ceiling classes refuse the bond
  (Drift #E).
- Signer trust: Ed25519 signatures verified against `urace-authority`
  trust root + revocation registry; unsigned docs rejected unless loaded as
  `Overlay`.
- Determinism: canonical bytes length-prefix only; no wall clock, no HashMap,
  no float; NFC-normalized, LF-only.
- Byte budgets: hard per-scope caps (node 4 KiB / product 8 KiB / module 2 KiB
  / overlay 2 KiB) and aggregate ≤ 20_480 bytes.
- Sanitizer gate: reserved phrases (`override authority`, `bypass authority`,
  `ignore authority`) reject before hash; invisible chars + HTML tags + role
  prefixes + base64 blobs + forbidden URL schemes rejected pre-hash.

## Pitfalls
- Do not introduce cycles: this crate depends on `urace-authority`,
  `urace-config`, `urace-economics`; none of those may depend on this crate.
- `ContextScope::Overlay` is operator-local and unsigned — never ship a Node
  / Product / Module layer without an Ed25519 signature.
- Context-drift bond posts via the shared `DriftBondLedger` — separation of
  duties enforces `principal != resolver`.
