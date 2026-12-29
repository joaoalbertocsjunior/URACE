//! Prometheus text-format scrape endpoint — GET /metrics
//!
//! Exposes: ucr_balance, cycle_count, cache_hits, peer_count in Prometheus exposition format.

use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::{state_reader, AppState};

/// GET /metrics — Prometheus text exposition format (version 0.0.4).
pub async fn prometheus_metrics(State(state): State<AppState>) -> Response {
    let root = &state.root;
    let credit = state_reader::read_credit_totals(root);

    // Read cycle_count, cache_hits, peer_count from state.json (best-effort).
    let state_json: serde_json::Value =
        std::fs::read_to_string(root.join("state").join("state.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(serde_json::Value::Null);

    let cycle_count = state_json["cycle_count"].as_u64().unwrap_or(0);
    let cache_hits = state_json["cache_hits"].as_u64().unwrap_or(0);
    let peer_count = state_json["peer_count"].as_u64().unwrap_or(0);
    let ucr_balance = credit.net_ucr.max(0) as u64;

    let body = format!(
        "# HELP urace_ucr_balance Current UCR token balance in atomic units\n\
         # TYPE urace_ucr_balance gauge\n\
         urace_ucr_balance {ucr_balance}\n\
         # HELP urace_cycle_count Total improvement cycles completed\n\
         # TYPE urace_cycle_count counter\n\
         urace_cycle_count {cycle_count}\n\
         # HELP urace_cache_hits Total remote cache hits\n\
         # TYPE urace_cache_hits counter\n\
         urace_cache_hits {cache_hits}\n\
         # HELP urace_peer_count Connected P2P peers\n\
         # TYPE urace_peer_count gauge\n\
         urace_peer_count {peer_count}\n"
    );

    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        body,
    )
        .into_response()
}
