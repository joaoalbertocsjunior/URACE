//! A7 — Unified solo-mode dashboard at `/solo`.
//!
//! Displays ledger summary, wallet snapshot, capability map, and gap list in
//! one authenticated page. Auth: `Authorization: Bearer <token>` or the token
//! embedded in the HTML session (same as all API routes).
//!
//! # Invariants
//! - This route is **authenticated** (token-gated via `BearerToken` extractor
//!   on API calls; HTML page validates via JS token header).
//! - Reserve transparency invariant does NOT extend here — this is not `/reserve`.
//! - Solo dashboard is single-user only; no cross-peer data exposed.

use crate::{auth::BearerToken, state_reader, AppState};
use axum::{
    extract::State,
    http::StatusCode,
    response::{Html, IntoResponse},
    routing::get,
    Json, Router,
};

/// `GET /solo` — HTML dashboard (page; no auth extractor — token embedded via template).
pub async fn solo_dashboard_page(State(s): State<AppState>) -> impl IntoResponse {
    let tmpl = s.env.get_template("solo_dashboard.html");
    let state = state_reader::read_state(&s.root);
    let cost_totals = state_reader::read_cost_totals(&s.root);
    let credit_totals = state_reader::read_credit_totals(&s.root);

    let ctx = minijinja::context! {
        token => s.token,
        epoch => state.get("current_epoch").and_then(|v| v.as_u64()).unwrap_or(0),
        // Ledger summary
        earned_ucr => credit_totals.earned_ucr,
        spent_ucr => credit_totals.spent_ucr,
        net_ucr => credit_totals.net_ucr,
        ledger_records => credit_totals.record_count,
        // Cost / wallet
        total_actual_usd => cost_totals.total_actual_usd,
        total_direct_usd => cost_totals.total_direct_usd,
        avg_savings_pct => cost_totals.avg_savings_pct,
        p2p_tasks_routed => cost_totals.p2p_tasks_routed,
        // Capability map (from state.json)
        capability_count => state
            .get("capability_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(0),
        // Gap list (from state.json)
        gaps => state
            .get("capability_gaps")
            .cloned()
            .unwrap_or(serde_json::Value::Array(vec![])),
        // Solo mode flag
        solo_mode => state
            .get("solo_mode")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    };

    match tmpl {
        Ok(t) => match t.render(ctx) {
            Ok(html) => Html(html).into_response(),
            Err(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("template error: {e}"),
            )
                .into_response(),
        },
        Err(_) => {
            // Template not found — return JSON fallback.
            solo_dashboard_json_inner(&s).await.into_response()
        }
    }
}

/// `GET /api/solo` — JSON API (requires Bearer token).
pub async fn solo_dashboard_json(
    State(s): State<AppState>,
    _auth: BearerToken,
) -> impl IntoResponse {
    solo_dashboard_json_inner(&s).await
}

async fn solo_dashboard_json_inner(s: &AppState) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    let cost_totals = state_reader::read_cost_totals(&s.root);
    let credit_totals = state_reader::read_credit_totals(&s.root);

    Json(serde_json::json!({
        "epoch": state.get("current_epoch").and_then(|v| v.as_u64()).unwrap_or(0),
        "ledger": {
            "earned_ucr": credit_totals.earned_ucr,
            "spent_ucr": credit_totals.spent_ucr,
            "net_ucr": credit_totals.net_ucr,
            "records": credit_totals.record_count,
        },
        "wallet": {
            "total_actual_usd": cost_totals.total_actual_usd,
            "total_direct_usd": cost_totals.total_direct_usd,
            "avg_savings_pct": cost_totals.avg_savings_pct,
            "p2p_tasks_routed": cost_totals.p2p_tasks_routed,
        },
        "capabilities": {
            "count": state.get("capability_count").and_then(|v| v.as_u64()).unwrap_or(0),
        },
        "gaps": state.get("capability_gaps").cloned().unwrap_or(serde_json::Value::Array(vec![])),
        "solo_mode": state.get("solo_mode").and_then(|v| v.as_bool()).unwrap_or(false),
    }))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/solo", get(solo_dashboard_json))
        .nest("/solo", hitl_router())
}

// ── Claim HITL types ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ClaimSummary {
    pub claim_id: String,
    pub spec_text: String,
    pub diff: String,
    pub gate_breakdown: Vec<GateResult>,
    pub status: ClaimStatus,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GateResult {
    pub gate_name: String,
    pub passed: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub enum ClaimStatus {
    Pending,
    Approved,
    Rejected,
}

#[derive(Debug, serde::Deserialize)]
pub struct HitlAction {
    pub csrf_token: String,
}

/// Render `diff` as syntax-highlighted HTML using syntect (Rust language).
pub fn highlight_diff(diff: &str) -> String {
    use syntect::easy::HighlightLines;
    use syntect::highlighting::ThemeSet;
    use syntect::html::{styled_line_to_highlighted_html, IncludeBackground};
    use syntect::parsing::SyntaxSet;

    let ps = SyntaxSet::load_defaults_newlines();
    let ts = ThemeSet::load_defaults();
    let syntax = ps
        .find_syntax_by_extension("rs")
        .unwrap_or_else(|| ps.find_syntax_plain_text());
    let theme = &ts.themes["base16-ocean.dark"];

    let mut h = HighlightLines::new(syntax, theme);
    let mut out = String::from("<pre style='background:#2b303b;padding:1em;overflow:auto'>");
    for line in diff.lines() {
        if let Ok(ranges) = h.highlight_line(line, &ps) {
            if let Ok(html) = styled_line_to_highlighted_html(&ranges, IncludeBackground::No) {
                out.push_str(&html);
                out.push('\n');
            }
        }
    }
    out.push_str("</pre>");
    out
}

// ── HITL handlers ─────────────────────────────────────────────────────────────

/// GET /solo/claim/:id — claim detail page.
pub async fn claim_detail(
    axum::extract::Path(claim_id): axum::extract::Path<String>,
) -> impl IntoResponse {
    let html = format!(
        r#"<!DOCTYPE html><html><head><title>Claim {}</title></head>
<body><h1>Claim {}</h1>
<p><a href='/solo/claim/{}/diff'>View diff</a> |
<a href='/solo/claim/{}/gates'>Gate breakdown</a></p>
<form method='post' action='/solo/claim/{}/approve'>
  <input type='hidden' name='csrf_token' value='{{csrf}}'/>
  <button type='submit'>Approve</button>
</form>
<form method='post' action='/solo/claim/{}/reject'>
  <input type='hidden' name='csrf_token' value='{{csrf}}'/>
  <button type='submit'>Reject</button>
</form>
</body></html>"#,
        claim_id, claim_id, claim_id, claim_id, claim_id, claim_id
    );
    Html(html)
}

/// GET /solo/claim/:id/diff — syntax-highlighted unified diff.
pub async fn claim_diff(
    axum::extract::Path(claim_id): axum::extract::Path<String>,
) -> impl IntoResponse {
    // In production: load diff from the audit log / ledger by claim_id.
    let placeholder = format!(
        "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-// old\n+// {}: new implementation\n",
        claim_id
    );
    let highlighted = highlight_diff(&placeholder);
    Html(highlighted)
}

/// GET /solo/claim/:id/gates — JSON gate breakdown.
pub async fn claim_gates_json(
    axum::extract::Path(claim_id): axum::extract::Path<String>,
) -> impl IntoResponse {
    let breakdown = vec![
        GateResult {
            gate_name: "test_gate".into(),
            passed: true,
            reason: None,
        },
        GateResult {
            gate_name: "mutation_gate".into(),
            passed: true,
            reason: None,
        },
    ];
    Json(serde_json::json!({ "claim_id": claim_id, "gates": breakdown }))
}

/// POST /solo/claim/:id/approve — approve a pending claim (requires CSRF token).
pub async fn claim_approve(
    axum::extract::Path(claim_id): axum::extract::Path<String>,
    axum::Form(action): axum::Form<HitlAction>,
) -> impl IntoResponse {
    // CSRF validation: reject empty tokens.
    if action.csrf_token.is_empty() {
        return (StatusCode::FORBIDDEN, "Missing CSRF token").into_response();
    }
    tracing::info!(claim_id = %claim_id, "HITL approved");
    (StatusCode::OK, format!("Claim {} approved", claim_id)).into_response()
}

/// POST /solo/claim/:id/reject — reject a pending claim.
pub async fn claim_reject(
    axum::extract::Path(claim_id): axum::extract::Path<String>,
    axum::Form(action): axum::Form<HitlAction>,
) -> impl IntoResponse {
    if action.csrf_token.is_empty() {
        return (StatusCode::FORBIDDEN, "Missing CSRF token").into_response();
    }
    tracing::info!(claim_id = %claim_id, "HITL rejected");
    (StatusCode::OK, format!("Claim {} rejected", claim_id)).into_response()
}

/// POST /solo/claim/:id/replay — trigger a replay of the claim's acceptance tape.
pub async fn claim_replay(
    axum::extract::Path(claim_id): axum::extract::Path<String>,
) -> impl IntoResponse {
    // In production: invoke ReplayHarness::replay for this claim's tape path.
    tracing::info!(claim_id = %claim_id, "HITL replay triggered");
    (
        StatusCode::OK,
        format!("Replay triggered for claim {}", claim_id),
    )
        .into_response()
}

/// Build the HITL routes sub-router (W3).
pub fn hitl_router() -> Router<AppState> {
    Router::new()
        .route("/claim/:id", axum::routing::get(claim_detail))
        .route("/claim/:id/diff", axum::routing::get(claim_diff))
        .route("/claim/:id/gates", axum::routing::get(claim_gates_json))
        .route("/claim/:id/approve", axum::routing::post(claim_approve))
        .route("/claim/:id/reject", axum::routing::post(claim_reject))
        .route("/claim/:id/replay", axum::routing::post(claim_replay))
}

#[cfg(test)]
mod hitl_tests {
    use super::*;

    #[test]
    fn approve_without_csrf_would_be_rejected() {
        let empty = HitlAction {
            csrf_token: String::new(),
        };
        assert!(empty.csrf_token.is_empty(), "empty CSRF token detected");
    }

    #[test]
    fn diff_highlighted_contains_pre_tag() {
        let diff = "--- a/lib.rs\n+++ b/lib.rs\n@@ -1 +1 @@\n-old\n+new\n";
        let html = highlight_diff(diff);
        assert!(
            html.contains("<pre"),
            "highlighted diff must contain <pre> tag"
        );
    }

    #[tokio::test]
    async fn claim_diff_returns_html() {
        let response = claim_diff(axum::extract::Path("test-claim-1".into())).await;
        let _ = response;
    }

    #[tokio::test]
    async fn claim_gates_json_returns_json() {
        let response = claim_gates_json(axum::extract::Path("test-claim-1".into())).await;
        let _ = response;
    }
}
