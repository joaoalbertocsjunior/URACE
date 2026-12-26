# urace-runtime

## Role
Core runtime loop library: integration-testable cycle driver, oracles, work/p2p/openhands dispatch, mint-pause hook, panic shield, health server, metrics.

## Entry points
- src/lib.rs — module surface
- src/runtime_loop/mod.rs — loop orchestrator
- src/runtime_loop/cycle.rs — single-cycle driver
- src/runtime_loop/oracles.rs — oracle evaluation
- src/runtime_loop/mint_pause_hook.rs — pause hook for emergency freeze
- src/runtime_loop/{p2p_dispatch, work_dispatch, openhands_dispatch, settlement_trigger}.rs — dispatchers
- src/runtime_loop/panic_shield.rs — panic recovery
- src/health_server.rs, src/metrics.rs, src/config.rs, src/state.rs, src/intent.rs, src/circuit_breaker.rs

## Local commands
cd core && cargo build -p urace-runtime -j1
cd core && cargo test --lib -p urace-runtime -j1

## Owned invariants
None owned directly; loop must honor Epoch anchor invariant (consumed from `urace-governance`) and Treasury breaker cadence (once per epoch at cycle tail).

## Pitfalls
- Lib target name is `urace_runtime` (underscore); use the package name `urace-runtime` for `cargo -p`.
- The runtime loop is designed to run without spawning a process — keep it `Send`-safe and avoid blocking I/O in the cycle driver.
- `panic_shield.rs` catches and reports; do not swallow panics silently in new dispatchers.
- Mint-pause hook runs before mint — adding a new mint path requires wiring through this hook.
