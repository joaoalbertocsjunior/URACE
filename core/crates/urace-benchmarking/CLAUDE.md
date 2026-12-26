# urace-benchmarking

## Role
Benchmark infrastructure: corpus loader, performance/regression/product benchmarks, P2P cost-qualification and study plan/runner, KPI ingester, cost-savings analysis.

## Entry points
- src/lib.rs — module surface (lib target `core_benchmarks`)
- src/benchmark_corpus.rs — corpus loader
- src/benchmark_performance.rs, src/benchmark_regression.rs — timed benchmarks
- src/benchmark_product.rs, src/benchmark_qualification.rs — domain benchmarks
- src/benchmark_runner.rs, src/benchmark_reports.rs — driver + reports
- src/p2p_cost_qualification.rs, src/p2p_pair_protocol.rs, src/p2p_study_plan.rs, src/p2p_study_runner.rs — P2P studies
- src/cost_savings.rs, src/kpi_ingester.rs — KPI + savings

## Local commands
cd core && cargo build -p urace-benchmarking -j1
cd core && cargo test --lib -p urace-benchmarking -j1

## Owned invariants
None owned at root-CLAUDE.md invariant level.

## Pitfalls
- Package name is `urace-benchmarking`; lib target name is `core_benchmarks` — use `-p urace-benchmarking` for cargo.
- Several `benchmark_*.rs` files are mirrored in `urace-qualification/`; when adding a benchmark category, decide whether it is corpus-level (here) or qualification-gated (there), never both.
- Benchmarks should not reach into live state files; load from the corpus.
