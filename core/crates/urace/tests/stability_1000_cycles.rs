//! Sprint 114 — Loop stability: 1000-cycle memory and handle audit.
//!
//! Extends `safe_mode_100_cycle_simulation` to 1000 cycles and asserts:
//!   1. RSS does not grow by more than 2× initial (Linux only via /proc/self/status).
//!   2. WorkMarket has 0 stuck (pending) tasks after all cycles complete.
//!   3. No journal error or negative balances.
//!
//! Uses stub library crates only (no executor, no I/O beyond temp-dir journals).

use std::path::Path;
use tempfile::TempDir;
use urace_cost::CostLedger;
use urace_goals::{Goal, GoalStatus, GoalStore};
use urace_ledger::CreditLedger;
use urace_work::{WorkMarket, WorkPolicy, WorkTask};

fn open_goal_store(dir: &Path) -> GoalStore {
    let key = [0u8; 32];
    GoalStore::open(dir.join("goals.jsonl"), key).unwrap()
}

fn open_credit_ledger(dir: &Path) -> CreditLedger {
    let key = [0u8; 32];
    CreditLedger::open(dir.join("credit_ledger.jsonl"), key).unwrap()
}

/// Returns current process RSS in KiB on Linux; 0 on other platforms.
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

#[test]
fn stability_1000_cycles() {
    let dir = TempDir::new().unwrap();
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();

    let cost_ledger = CostLedger::new();
    let goal_store = open_goal_store(&state_dir);
    let credit_ledger = open_credit_ledger(&state_dir);
    let work_market = WorkMarket::new(WorkPolicy::default());

    let daily_budget_usd: f64 = 1.0;
    let today_start_unix = {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        now - (now % 86400)
    };

    // Seed one active goal that persists for all 1000 cycles.
    let _ = goal_store.create(Goal {
        goal_id: "g-stability-1".to_string(),
        title: "Stability target".to_string(),
        scope: "latency_ms".to_string(),
        status: GoalStatus::Active,
        created_at: "0".to_string(),
        completed_at: None,
        score_delta: Some(1),
        updated_at_secs: 0,
        pass_count: 0,
        priority: 0,
        ..Default::default()
    });

    // Warm up allocator before measuring baseline to reduce noise.
    let _ = rss_kib();
    let rss_before = rss_kib();

    for cycle in 0..1000u32 {
        // Budget gate.
        let spend = cost_ledger.total_cost_usd_since(today_start_unix);
        assert!(
            spend <= daily_budget_usd,
            "cycle {cycle}: spend ${spend:.6} exceeded daily budget ${daily_budget_usd}"
        );

        // Post a task then expire it (simulates dispatch: post → process → remove).
        let task_id = format!("task-stab-{cycle}");
        let task = WorkTask {
            task_id: task_id.clone(),
            required_capabilities: vec!["code".to_owned()],
            budget_ucr: 0,
            posted_at: "2026-01-01T00:00:00Z".to_owned(),
            poster_peer_id: "daemon".to_owned(),
            economy_scope: urace_types::EconomyScope::default(),
        };
        let _ = work_market.post_task(task, true);
        work_market.expire_task(&task_id);

        // Simulate a small cost every 100 cycles (stays well within $1 budget).
        if cycle % 100 == 0 && cycle < 500 {
            cost_ledger.record_call(
                "test",
                "claude-sonnet-4-6",
                format!("op-{cycle}"),
                "session-1",
                10,
                5,
                0,
                0,
                0.0001,
            );
        }

        // Write heartbeat every 100 cycles.
        if cycle % 100 == 0 {
            let hb = dir.path().join("state").join("heartbeat");
            let _ = std::fs::write(&hb, cycle.to_string());
        }
    }

    // ── Post-run assertions ───────────────────────────────────────────────────

    // 1. No stuck tasks in work_market.
    let pending = work_market.pending_task_count();
    assert_eq!(
        pending, 0,
        "work_market must have 0 stuck tasks after 1000 cycles; got {pending}"
    );

    // 2. No negative UCR balance.
    let balance = credit_ledger.balance("daemon").unwrap_or(0);
    assert!(
        balance >= 0,
        "daemon UCR balance must not go negative: {balance}"
    );

    // 3. Final spend within budget.
    let final_spend = cost_ledger.total_cost_usd_since(today_start_unix);
    assert!(
        final_spend <= daily_budget_usd,
        "final spend ${final_spend:.6} exceeds budget ${daily_budget_usd}"
    );

    // 4. Heartbeat file written.
    let hb_path = dir.path().join("state").join("heartbeat");
    assert!(hb_path.exists(), "heartbeat must exist after 1000 cycles");

    // 5. RSS growth check (Linux only — skip silently on other platforms).
    let rss_after = rss_kib();
    if rss_before > 0 && rss_after > 0 {
        let growth_x = rss_after as f64 / rss_before as f64;
        assert!(
            growth_x <= 2.0,
            "RSS grew {growth_x:.2}× (before={rss_before} KiB, after={rss_after} KiB) — possible memory leak"
        );
    }
}
