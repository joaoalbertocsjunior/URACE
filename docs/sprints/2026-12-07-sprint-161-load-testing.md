# Sprint 161 — Load testing: 100 concurrent cycles, throughput and latency measurement

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

`urace/tests/load/concurrent_cycles.rs` spawns 100 tokio tasks each running `run_one_cycle()` with a shared `LoopContext`. Measures p50/p95/p99 cycle latency and peak memory growth. Asserts p99 < 2 s and memory growth < 1 MB per 100 cycles.

## Background

`urace/tests/stability_1000_cycles.rs` (148 lines) runs 1,000 cycles sequentially — it proves no handle leaks over time but does not test concurrent access. The runtime uses `DashMap` for the routing table and `Arc<Mutex<>>` for work market, reputation ledger, and P2P service. Under concurrent load these contention points could serialize unexpectedly or deadlock.

Tokio's work-stealing scheduler means concurrent `run_one_cycle()` calls on a multi-threaded runtime surface real contention. 100 concurrent cycles is a reasonable upper bound for a node handling burst traffic.

## Changes required

### `core/crates/urace/tests/load/concurrent_cycles.rs` (new)

```rust
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn concurrent_100_cycles_p99_under_2s() {
    let ctx = Arc::new(build_test_loop_context().await);
    let handles: Vec<_> = (0..100).map(|_| {
        let ctx = ctx.clone();
        let start = Instant::now();
        tokio::spawn(async move { run_one_cycle(&ctx).await; start.elapsed() })
    }).collect();
    let mut latencies: Vec<Duration> = join_all(handles).await
        .into_iter().map(|r| r.unwrap()).collect();
    latencies.sort();
    let p99 = latencies[98];
    assert!(p99 < Duration::from_secs(2), "p99={p99:?}");
    // Memory check via /proc/self/status VmRSS delta
    assert_memory_growth_under_mb(1);
}
```

Add `Cargo.toml` optional `jemalloc` feature for `tikv-jemalloc-ctl` memory stats (Linux only, feature-gated).

## Acceptance criteria

```sh
cargo test -p urace --test concurrent_cycles -- --ignored
```

Test passes with p99 < 2 s and memory growth < 1 MB per 100 cycles. Output prints human-readable latency table (p50, p95, p99).

## What this closes

`stability_1000_cycles` (Sprint 114) proves memory and handle stability over 1,000 cycles with a stub planner. It does not measure throughput or latency under load. 10,000 cycles with real work dispatch exercises the work queue, cost ledger, and goal store under sustained pressure. The latency floor from Sprint 117 (`cycle_latency_under_ceiling`) is a 500ms ceiling on 10 cycles — this sprint extends that proof to 10,000 cycles.

## Dependencies

Sprints 128–132 (refactored loop exposing `run_one_cycle`), Sprint 120
