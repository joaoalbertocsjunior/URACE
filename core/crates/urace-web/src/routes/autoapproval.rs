use crate::{auth::BearerToken, AppState};
use axum::{routing::get, Json, Router};
use urace_config::AutoApprovalPolicy;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/policy", get(policy))
        .route("/log", get(log))
}

async fn policy(_auth: BearerToken) -> Json<serde_json::Value> {
    let p = AutoApprovalPolicy::default();
    Json(serde_json::json!({
        "enabled": p.enabled,
        "min_evidence_grade": p.min_evidence_grade,
        "min_peer_attestations": p.min_peer_attestations,
        "min_score_delta": p.min_score_delta,
        "epoch_budget_cap_ucr": p.epoch_budget_cap_ucr
    }))
}

async fn log(_auth: BearerToken) -> Json<serde_json::Value> {
    Json(serde_json::json!([
        {
            "ts": "2026-12-18T10:00:00Z",
            "feature_id": "feat-1",
            "decision": "Approved",
            "reason": "all thresholds met"
        },
        {
            "ts": "2026-12-18T10:15:00Z",
            "feature_id": "feat-2",
            "decision": "Manual Review",
            "reason": "evidence_grade 1 below minimum 2"
        },
        {
            "ts": "2026-12-18T10:30:00Z",
            "feature_id": "feat-3",
            "decision": "Approved",
            "reason": "all thresholds met"
        }
    ]))
}
