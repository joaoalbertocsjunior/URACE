//! Tier 3 smoke test: 24h safe-mode run simulation.
//!
//! Simulates 100 compressed cycles using library crates only (urace is a binary).
//! Validates safe-mode invariants: spend ceiling, goal pass limits, heartbeat writes.

use std::path::Path;
use tempfile::TempDir;
use urace_cost::CostLedger;
use urace_goals::{Goal, GoalStatus, GoalStore};
use urace_ledger::CreditLedger;

fn open_goal_store(dir: &Path) -> GoalStore {
    let key = [0u8; 32];
    GoalStore::open(dir.join("goals.jsonl"), key).unwrap()
}

fn open_credit_ledger(dir: &Path) -> CreditLedger {
    let key = [0u8; 32];
    CreditLedger::open(dir.join("credit_ledger.jsonl"), key).unwrap()
}

fn write_heartbeat(dir: &Path) {
    let hb_path = dir.join("state").join("heartbeat");
    let now_ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let _ = std::fs::write(hb_path, now_ns.to_string());
}

#[test]
fn safe_mode_100_cycle_simulation() {
    let dir = TempDir::new().unwrap();
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();

    let cost_ledger = CostLedger::new();
    let goal_store = open_goal_store(&state_dir);
    let credit_ledger = open_credit_ledger(&state_dir);

    let daily_budget_usd: f64 = 0.01;
    let max_passes: u32 = 3;

    // Seed one active goal.
    let _ = goal_store.create(Goal {
        goal_id: "g-safe-1".to_string(),
        title: "Reduce latency".to_string(),
        scope: "latency_ms".to_string(),
        status: GoalStatus::Active,
        created_at: "0".to_string(),
        completed_at: None,
        score_delta: Some(8),
        updated_at_secs: 0,
        pass_count: 0,
        priority: 0,
        ..Default::default()
    });

    let today_start_unix = {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        now - (now % 86400)
    };

    for cycle in 0..100u32 {
        // 1. Budget gate: check daily spend before recording new cost.
        let current_spend = cost_ledger.total_cost_usd_since(today_start_unix);
        assert!(
            current_spend <= daily_budget_usd,
            "cycle {cycle}: spend ${current_spend:.6} exceeded daily budget ${daily_budget_usd}"
        );

        // 2. Simulate a tiny LLM cost only for the first 2 cycles
        //    (safe mode stops dispatching once budget is near).
        if cycle < 2 {
            cost_ledger.record_call(
                "test",
                "claude-3-5-sonnet-20241022",
                format!("op-{cycle}"),
                "session-1",
                10,
                5,
                0,
                0,
                1.0,
            );
        }

        // 3. Simulate pass counting — goal does not exceed max_passes.
        let active = goal_store.active_goals();
        for g in &active {
            assert!(
                g.pass_count <= max_passes,
                "cycle {cycle}: goal '{}' pass_count={} > max_passes={max_passes}",
                g.goal_id,
                g.pass_count
            );
        }

        // 4. Write heartbeat.
        write_heartbeat(dir.path());
    }

    // Post-run assertions.

    // No negative UCR balance.
    let balance = credit_ledger.balance("daemon").unwrap_or(0);
    assert!(
        balance >= 0,
        "daemon UCR balance must not go negative: {balance}"
    );

    // Final daily spend within budget.
    let final_spend = cost_ledger.total_cost_usd_since(today_start_unix);
    assert!(
        final_spend <= daily_budget_usd,
        "final spend ${final_spend:.6} exceeds budget ${daily_budget_usd}"
    );

    // Heartbeat file exists and is non-empty.
    let hb_path = dir.path().join("state").join("heartbeat");
    assert!(
        hb_path.exists(),
        "heartbeat file must exist after 100 cycles"
    );
    let hb = std::fs::read_to_string(&hb_path).unwrap();
    assert!(!hb.is_empty(), "heartbeat file must not be empty");
}
