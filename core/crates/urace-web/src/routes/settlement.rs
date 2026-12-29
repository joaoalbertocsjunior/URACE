use crate::{auth::BearerToken, state_reader, AppState};
use axum::{
    extract::State,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/status", get(settlement_status))
        .route("/request", post(settlement_request))
        .route("/history", get(settlement_history))
}

async fn settlement_status(
    State(s): State<AppState>,
    _auth: BearerToken,
) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    let status = state.get("settlement_status").cloned().unwrap_or_else(|| {
        serde_json::json!({
            "balance_units": 0,
            "pending_entitlements": 0,
            "rail": "none",
            "error": "unavailable"
        })
    });
    Json(status)
}

#[derive(Deserialize)]
pub struct SettlementRequest {
    pub amount: i64,
    pub destination: String,
    pub rail: String,
}

async fn settlement_request(
    State(_s): State<AppState>,
    _auth: BearerToken,
    Json(body): Json<SettlementRequest>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "unavailable",
        "error": "Settlement request requires a running daemon. Use `urace settle` from the CLI.",
        "rail": body.rail,
        "amount": body.amount,
        "destination": body.destination
    }))
}

async fn settlement_history(
    State(s): State<AppState>,
    _auth: BearerToken,
) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    let receipts = state
        .get("settlement_receipts")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Json(serde_json::json!({ "receipts": receipts }))
}
