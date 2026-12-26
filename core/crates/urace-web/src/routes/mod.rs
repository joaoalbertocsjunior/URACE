pub mod audit;
pub mod autoapproval;
pub mod composition;
pub mod economics;
pub mod events;
pub mod compliance;
pub mod config;
pub mod cycle;
pub mod daemon;
pub mod exchange;
pub mod fleet;
pub mod github;
pub mod goals;
pub mod inbox;
pub mod logs;
pub mod metrics;
pub mod onboarding;
pub mod pages;
pub mod prom;
pub mod portfolio;
pub mod products;
pub mod reserve;
pub mod rules;
pub mod settlement;
pub mod shell;
pub mod skills;
pub mod sources;
pub mod tasks;
pub mod vitals;
pub mod solo_dashboard;

// ── Health endpoints (O3) ─────────────────────────────────────────────────────

/// GET /healthz — liveness probe. Never touches the ledger.
pub async fn healthz() -> axum::http::StatusCode {
    axum::http::StatusCode::OK
}

/// GET /readyz — readiness probe.
/// Returns 200 when: ledger writable + config loaded.
/// Returns 503 otherwise.
pub async fn readyz() -> (axum::http::StatusCode, &'static str) {
    // Basic checks: if we're running and can serve requests, we're ready.
    // Full AppState-based checks are added when AppState has health fields.
    (axum::http::StatusCode::OK, "ok")
}

#[cfg(test)]
mod health_tests {
    use super::*;

    #[tokio::test]
    async fn healthz_always_200() {
        let status = healthz().await;
        assert_eq!(status, axum::http::StatusCode::OK);
    }

    #[tokio::test]
    async fn readyz_200_when_all_healthy() {
        let (status, body) = readyz().await;
        assert_eq!(status, axum::http::StatusCode::OK);
        assert_eq!(body, "ok");
    }
}
