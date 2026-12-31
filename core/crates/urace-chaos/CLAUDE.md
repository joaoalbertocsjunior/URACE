# urace-chaos

## Role
In-process network chaos shim for integration tests. Injects partition, latency, and packet drop between test nodes. Zero cost when disabled (inline atomic loads).

## Entry points
- src/lib.rs — `ChaosShim` (partition toggle, latency ms, drop bps)

## Local commands
cd core && cargo build -p urace-chaos -j1
cd core && cargo test --lib -p urace-chaos -j1

## Owned invariants
- Zero cost when disabled: all enabled-checks are one `AtomicBool::load(Relaxed)`.
- Drop rate is basis points (bps), denominator 10_000 (= 100%); never confuse bps with percent.
- Shim is test-only: never wire a `ChaosShim` into a non-test runtime path.

## Pitfalls
- `Ordering::Relaxed` is intentional; strengthening it changes test timing without changing semantics.
- Latency injection is sleep-based; keep budgets short — chaos tests must stay sub-linear per `TestGrowthGate`.
- Partition state is a single bool — do not model asymmetric partitions by racing two shims; model them with routing instead.
