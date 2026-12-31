# urace-proptest-gate

## Role
Property-based testing gate. Parses touched `.rs` files with `syn`, emits proptest harnesses for public functions, runs them, reports shrunk failures.

## Entry points
- src/lib.rs — `ProptestGate::evaluate`, `ProptestGateParams`, `GateDecision`

## Local commands
cd core && cargo build -p urace-proptest-gate -j1
cd core && cargo test --lib -p urace-proptest-gate -j1

## Owned invariants
- Cases-per-fn bounded by `ProptestGateParams::cases_per_fn`; proptest shrinks on failure and returns the minimal counter-example.
- Only `pub fn` items are candidates; private helpers are not fuzzed.
- Failure path emits `GateDecision::Fail { reason, score }` with the shrunk input embedded.

## Pitfalls
- `syn` parse failures must be reported as skip, not silent pass — never treat an unparseable file as green.
- Arbitrary impls must exist for every arg type; types without a known strategy must not generate harnesses.
- Keep proptest invocations sub-linear per `TestGrowthGate`; do not raise `cases_per_fn` unboundedly.
