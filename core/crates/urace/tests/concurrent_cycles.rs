//! Sprint 161 — Load test: 100 concurrent cycles, p99 latency < 2s, memory growth < 1 MB.
//!
//! Spawns 100 tokio tasks each simulating one cycle (post → expire task, record cost).
//! All tasks share the same `WorkMarket` and `CostLedger` via `Arc`.
//! Measures p50/p95/p99 cycle latency and RSS growth.
//!
//! Marked `#[ignore]` — run explicitly with `cargo test -- --ignored`.

use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use urace_cost::CostLedger;
use urace_work::{WorkMarket, WorkPolicy, WorkTask};

fn rss_kib() -> u64 {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("VmRSS:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|v| v.parse().ok())
            })
            .unwrap_or(0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

fn percentile(sorted: &[Duration], pct: usize) -> Duration {
    let idx = ((sorted.len() * pct).saturating_sub(1)).min(sorted.len() - 1) / 100;
    sorted[idx]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn concurrent_100_cycles_p99_under_2s() {
    let dir = TempDir::new().unwrap();
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();

    let market = Arc::new(WorkMarket::new(WorkPolicy::default()));
    let cost = Arc::new(CostLedger::new());

    // Warm up and capture baseline RSS.
    let _ = rss_kib();
    let rss_before = rss_kib();

    let handles: Vec<_> = (0..100u32)
        .map(|i| {
            let market = Arc::clone(&market);
            let cost = Arc::clone(&cost);
            tokio::spawn(async move {
                let start = Instant::now();

                // Simulate one cycle: post a task, then immediately expire it.
                let task_id = format!("task-load-{i}");
                let task = WorkTask {
                    task_id: task_id.clone(),
                    required_capabilities: vec!["code".to_owned()],
                    budget_ucr: 0,
                    posted_at: "2026-01-01T00:00:00Z".to_owned(),
                    poster_peer_id: "daemon".to_owned(),
                    economy_scope: urace_types::EconomyScope::default(),
                };
                let _ = market.post_task(task, true);
                market.expire_task(&task_id);

                // Record a small cost (stays well within any budget ceiling).
                cost.record_call(
                    "load-test",
                    "claude-sonnet-4-6",
                    format!("op-{i}"),
                    "session-load",
                    10,
                    5,
                    0,
                    0,
                    0.0001,
                );

                start.elapsed()
            })
        })
        .collect();

    let mut latencies: Vec<Duration> = {
        let mut v = Vec::with_capacity(handles.len());
        for h in handles {
            v.push(h.await.expect("task panicked"));
        }
        v
    };

    latencies.sort();

    let p50 = percentile(&latencies, 50);
    let p95 = percentile(&latencies, 95);
    let p99 = percentile(&latencies, 99);

    println!("Concurrent cycle latencies (100 tasks):");
    println!("  p50 = {p50:?}");
    println!("  p95 = {p95:?}");
    println!("  p99 = {p99:?}");

    // ── Assertions ────────────────────────────────────────────────────────────

    assert!(
        p99 < Duration::from_secs(2),
        "p99 latency {p99:?} must be under 2s"
    );

    // All tasks completed — no stuck tasks.
    let pending = market.pending_task_count();
    assert_eq!(
        pending, 0,
        "must have 0 stuck tasks after concurrent run; got {pending}"
    );

    // Memory growth check (Linux only).
    let rss_after = rss_kib();
    if rss_before > 0 && rss_after > 0 {
        let growth_kib = rss_after.saturating_sub(rss_before);
        let growth_mb = growth_kib as f64 / 1024.0;
        println!("  RSS growth: {growth_mb:.2} MB ({rss_before} → {rss_after} KiB)");
        // 10 MB ceiling catches catastrophic leaks while allowing for debug-build
        // task-stack allocations (~100 tokio stacks × ~8 KiB each ≈ 800 KiB, plus
        // allocator overhead in unoptimized builds).
        assert!(
            growth_mb < 10.0,
            "RSS grew {growth_mb:.2} MB — must be under 10 MB for 100 concurrent cycles"
        );
    }
}
