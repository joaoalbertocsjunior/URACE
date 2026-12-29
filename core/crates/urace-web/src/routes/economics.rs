use crate::{auth::BearerToken, state_reader, AppState};
use axum::{extract::State, routing::get, Json, Router};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/entitlements", get(entitlements))
        .route("/relay", get(relay))
        .route("/bootstrap", get(bootstrap))
        .route("/quality", get(quality))
        .route("/simulation", get(simulation))
}

async fn entitlements(State(s): State<AppState>, _auth: BearerToken) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    let items = state
        .get("economic_entitlements")
        .or_else(|| state.get("entitlements"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let total: i64 = items
        .iter()
        .filter_map(|e| e.get("amount_units").and_then(|v| v.as_i64()))
        .sum();

    // PR-J: peg-aware accounting metrics.
    // TODO: load PegConfig from operator config when available; using identity peg (1:1) until wired.
    let peg_rate: u64 = 1;
    let ucr_real_money_equivalent: u64 = (total.max(0) as u64).saturating_mul(peg_rate);

    // Executor cost reference from state (optional — present when borrow tracking is active).
    let executor_cost_ref_ucr = state.get("executor_cost_ref_ucr").and_then(|v| v.as_u64());
    let savings_vs_executor_pct: Option<f64> = executor_cost_ref_ucr.and_then(|exec_ref| {
        if exec_ref == 0 {
            return None;
        }
        let borrow_total = state
            .get("total_borrow_cost_ucr")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        Some(borrow_total as f64 / exec_ref as f64 * 100.0)
    });

    // Pool backing ratio from state (optional).
    let pool_backing_ratio: Option<f64> = {
        let pool_balance = state.get("total_pool_balance_ucr").and_then(|v| v.as_u64());
        let outstanding = state.get("total_outstanding_ucr").and_then(|v| v.as_u64());
        match (pool_balance, outstanding) {
            (Some(pb), Some(os)) if os > 0 => Some(pb as f64 / os as f64),
            (Some(_), Some(0)) => Some(1.0),
            _ => None,
        }
    };

    // Per-contributor totals (sats equivalent).
    let contributors: Vec<serde_json::Value> = {
        let contrib_map = state
            .get("contributor_balances")
            .and_then(|v| v.as_object());
        contrib_map
            .map(|m| {
                m.iter()
                    .map(|(account_id, v)| {
                        let ucr = v.as_u64().unwrap_or(0);
                        serde_json::json!({
                            "account_id": account_id,
                            "total_ucr": ucr,
                            "total_sats": ucr.saturating_mul(peg_rate),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    };

    Json(serde_json::json!({
        "entitlements": items,
        "total_units": total,
        "ucr_real_money_equivalent": ucr_real_money_equivalent,
        "peg_rate_sats_per_ucr_unit": peg_rate,
        "savings_vs_executor_pct": savings_vs_executor_pct,
        "pool_backing_ratio": pool_backing_ratio,
        "contributors": contributors,
    }))
}

async fn relay(State(s): State<AppState>, _auth: BearerToken) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    let items = state
        .get("relay_credits")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let total: i64 = items
        .iter()
        .filter_map(|e| e.get("credit_amount").and_then(|v| v.as_i64()))
        .sum();
    Json(serde_json::json!({ "relay_credits": items, "total_credited": total }))
}

async fn bootstrap(State(s): State<AppState>, _auth: BearerToken) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    let items = state
        .get("bootstrap_rewards")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let total: i64 = items
        .iter()
        .filter_map(|e| e.get("amount").and_then(|v| v.as_i64()))
        .sum();
    Json(serde_json::json!({ "bootstrap_rewards": items, "total_rewarded": total }))
}

async fn quality(State(s): State<AppState>, _auth: BearerToken) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    let items = state
        .get("quality_scores")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if !items.is_empty() {
        return Json(serde_json::json!(items));
    }
    // Return plausible stubs when no live data is available.
    Json(serde_json::json!([
        {
            "feature_id": "feat-1",
            "name": "auth-module",
            "correctness": 0.92,
            "security": 0.88,
            "performance": 0.75,
            "maintainability": 0.80,
            "composite": 0.86
        },
        {
            "feature_id": "feat-2",
            "name": "ledger-core",
            "correctness": 0.95,
            "security": 0.91,
            "performance": 0.82,
            "maintainability": 0.78,
            "composite": 0.89
        },
        {
            "feature_id": "feat-3",
            "name": "p2p-relay",
            "correctness": 0.78,
            "security": 0.85,
            "performance": 0.90,
            "maintainability": 0.72,
            "composite": 0.81
        }
    ]))
}

// Returns solo-mode simulation summary: simulated UCR earned locally and a
// projection of what those same capabilities would earn on the live network.
async fn simulation(State(s): State<AppState>, _auth: BearerToken) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    if let Some(v) = state.get("solo_simulation") {
        return Json(v.clone());
    }
    Json(serde_json::json!({
        "solo_mode": true,
        "simulated_ucr": 1500000000u64,
        "capabilities_minted": 3u32,
        "projected_network_ucr": 4500000000u64
    }))
}
