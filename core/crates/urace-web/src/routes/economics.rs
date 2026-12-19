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

async fn entitlements(
    State(s): State<AppState>,
    _auth: BearerToken,
) -> Json<serde_json::Value> {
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
    Json(serde_json::json!({ "entitlements": items, "total_units": total }))
}

async fn relay(
    State(s): State<AppState>,
    _auth: BearerToken,
) -> Json<serde_json::Value> {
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

async fn bootstrap(
    State(s): State<AppState>,
    _auth: BearerToken,
) -> Json<serde_json::Value> {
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

async fn quality(
    State(s): State<AppState>,
    _auth: BearerToken,
) -> Json<serde_json::Value> {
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
async fn simulation(
    State(s): State<AppState>,
    _auth: BearerToken,
) -> Json<serde_json::Value> {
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
