use crate::{auth::BearerToken, AppState};
use axum::{extract::State, routing::get, Json, Router};

pub fn router() -> Router<AppState> {
    Router::new().route("/steps", get(onboarding_steps))
}

async fn onboarding_steps(
    State(_s): State<AppState>,
    _auth: BearerToken,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "steps": [
            {"n": 1, "title": "Install & start", "detail": "urace run --solo"},
            {"n": 2, "title": "Add a goal", "detail": "urace goal add 'improve test coverage'"},
            {"n": 3, "title": "Watch a cycle", "detail": "urace run --cycles 1"},
            {"n": 4, "title": "Check earnings", "detail": "urace settle status"},
            {"n": 5, "title": "Request payout", "detail": "urace settle lightning generate-invoice --amount 1000"}
        ]
    }))
}
