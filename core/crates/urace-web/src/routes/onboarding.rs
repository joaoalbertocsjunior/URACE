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
            {"n": 1, "title": "Set up local environment", "detail": "urace init --solo"},
            {"n": 2, "title": "Start the improvement loop", "detail": "urace run --solo"},
            {"n": 3, "title": "Open the web UI", "detail": "http://localhost:8080"},
            {"n": 4, "title": "Review auto-approved capabilities", "detail": "Open the Governance tab in the web UI"},
            {"n": 5, "title": "Connect to the P2P network", "detail": "urace network bootstrap <peer-addr>  (when ready to earn real UCR)"}
        ]
    }))
}
