use crate::{auth::BearerToken, state_reader, AppState};
use axum::{extract::State, routing::get, Json, Router};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/entitlements", get(entitlements))
        .route("/relay", get(relay))
        .route("/bootstrap", get(bootstrap))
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
