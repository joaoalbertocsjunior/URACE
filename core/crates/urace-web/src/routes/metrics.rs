//! Live metrics endpoints.
//!
//! * `GET /api/metrics/live`   — cost, UCR credit, and EVM settlement snapshot
//! * `GET /api/metrics/stream` — SSE stream (snapshot + keep-alive)
//!
//! Financial data is derived from append-only JSONL files written by the daemon:
//! - `state/cost_journal.jsonl`  → cost totals (CostComparison entries)
//! - `state/credit.jsonl`        → UCR earned / spent / net balance
//!
//! EVM settlement balance is queried live when `URACE_EVM_RPC_URL`,
//! `URACE_EVM_CONTRACT_ADDR`, and `URACE_EVM_OWNER_ADDR` are all set.
//! Missing configuration returns a structured `not_configured` placeholder.

use crate::{auth::BearerToken, state_reader, AppState};
use axum::{
    extract::{Query, State},
    response::sse::{Event, KeepAlive, Sse},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use futures::stream;
use serde::Deserialize;
use serde_json::{json, Value};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/live", get(live_metrics))
        .route("/stream", get(metrics_stream))
        .route("/timeseries", get(timeseries))
}

// ── EVM balance ────────────────────────────────────────────────────────────────

/// Configuration read from env vars for the EVM balance query.
struct EvmBalanceConfig {
    rpc_url: String,
    contract_address: String,
    owner_address: String,
    chain_id: u64,
}

impl EvmBalanceConfig {
    /// Returns `Err` with a human-readable reason when any required var is missing.
    fn from_env() -> Result<Self, String> {
        let rpc_url = std::env::var("URACE_EVM_RPC_URL")
            .map_err(|_| "URACE_EVM_RPC_URL not set".to_string())?;
        if rpc_url.is_empty() {
            return Err("URACE_EVM_RPC_URL is empty".into());
        }
        let contract_address = std::env::var("URACE_EVM_CONTRACT_ADDR")
            .map_err(|_| "URACE_EVM_CONTRACT_ADDR not set".to_string())?;
        let owner_address = std::env::var("URACE_EVM_OWNER_ADDR")
            .map_err(|_| "URACE_EVM_OWNER_ADDR not set".to_string())?;
        let chain_id = std::env::var("URACE_EVM_CHAIN_ID")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(137); // Polygon mainnet default
        Ok(EvmBalanceConfig {
            rpc_url,
            contract_address,
            owner_address,
            chain_id,
        })
    }
}

/// Query `balanceOf(owner)` on the ERC-20 contract via `eth_call`.
async fn fetch_erc20_balance(cfg: &EvmBalanceConfig) -> Result<u128, String> {
    let clean = cfg.owner_address.trim_start_matches("0x");
    let data = format!("0x70a08231{:0>64}", clean);
    let body = json!({
        "jsonrpc": "2.0",
        "method": "eth_call",
        "params": [{"to": cfg.contract_address, "data": data}, "latest"],
        "id": 1
    });
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let resp: Value = client
        .post(&cfg.rpc_url)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    if let Some(err) = resp.get("error") {
        return Err(err.to_string());
    }
    let hex = resp
        .get("result")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "no result in eth_call response".to_string())?;
    u128::from_str_radix(hex.trim_start_matches("0x"), 16)
        .map_err(|e| format!("balance parse: {e}"))
}

/// Build the EVM balance section of the metrics snapshot.
async fn evm_balance_snapshot() -> Value {
    let cfg = match EvmBalanceConfig::from_env() {
        Ok(c) => c,
        Err(reason) => {
            return json!({
                "status": "not_configured",
                "reason": reason,
                "balance_raw": null,
                "balance_display": null,
                "contract_address": null,
                "owner_address": null,
                "chain_id": null
            });
        }
    };

    match fetch_erc20_balance(&cfg).await {
        Ok(balance) => json!({
            "status": "ok",
            "balance_raw": balance.to_string(),
            "balance_display": format_token_balance(balance),
            "contract_address": cfg.contract_address,
            "owner_address": cfg.owner_address,
            "chain_id": cfg.chain_id
        }),
        Err(error) => json!({
            "status": "rpc_error",
            "error": error,
            "balance_raw": null,
            "balance_display": null,
            "contract_address": cfg.contract_address,
            "owner_address": cfg.owner_address,
            "chain_id": cfg.chain_id
        }),
    }
}

/// Format a raw token balance (assumed 18-decimal ERC-20) as a human-readable string.
fn format_token_balance(raw: u128) -> String {
    let whole = raw / 1_000_000_000_000_000_000u128;
    let frac = (raw % 1_000_000_000_000_000_000u128) / 1_000_000_000_000u128; // 6 decimal places
    format!("{whole}.{frac:06}")
}

// ── Core snapshot ──────────────────────────────────────────────────────────────

async fn metrics_snapshot(root: &std::path::Path) -> Value {
    let state = state_reader::read_state(root);
    let costs = state_reader::read_cost_totals(root);
    let credits = state_reader::read_credit_totals(root);
    let evm = evm_balance_snapshot().await;

    // Lifecycle / cycle fields from state.json.
    let aps_score = state
        .get("aps_score")
        .or_else(|| state.get("current_aps_score"))
        .cloned()
        .unwrap_or(Value::Null);

    let cycle_count = state
        .get("checkpoints")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);

    let evidence_count = state
        .get("evidence")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);

    let objectives_count = state
        .get("objectives")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);

    let metrics_sub = state.get("metrics").cloned().unwrap_or(Value::Null);

    let cycle_started = state
        .get("cycle_started_count")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let cycle_completed = state
        .get("cycle_completed_count")
        .and_then(|v| v.as_u64())
        .unwrap_or(cycle_count as u64);
    let cycle_last_outcome = state
        .get("last_cycle_outcome")
        .cloned()
        .unwrap_or(Value::Null);
    let cycle_last_id = state.get("last_cycle_id").cloned().unwrap_or(Value::Null);

    // UCR unit = 10^8; convert to display units.
    const UNIT: i64 = urace_economics::UNIT as i64;
    let earned_unit = credits.earned_ucr as f64 / UNIT as f64;
    let spent_unit = credits.spent_ucr as f64 / UNIT as f64;
    let net_unit = credits.net_ucr as f64 / UNIT as f64;

    json!({
        // Lifecycle
        "aps_score": aps_score,
        "cycle_count": cycle_count,
        "evidence_count": evidence_count,
        "objectives_count": objectives_count,
        "metrics": metrics_sub,
        "cycle_started": cycle_started,
        "cycle_completed": cycle_completed,
        "cycle_last_outcome": cycle_last_outcome,
        "cycle_last_id": cycle_last_id,
        // Cost (USD spent on LLM calls)
        // savings_basis: "pricing_table" means the baseline is computed from the
        // compiled provider pricing table, not from a caller-supplied estimate.
        // Savings are only non-zero when URACE routes tasks through the P2P
        // network and peers bid below list price.
        "cost": {
            "total_actual_usd": costs.total_actual_usd,
            "total_direct_baseline_usd": costs.total_direct_usd,
            "avg_savings_pct": costs.avg_savings_pct,
            "record_count": costs.record_count,
            "last_at": costs.last_at,
            "savings_basis": "pricing_table",
            "savings_requires_p2p": true,
            "journal_seq_ok": costs.seq_monotonic,
        },
        // UCR token ledger
        "ledger": {
            "earned_ucr": credits.earned_ucr,
            "spent_ucr": credits.spent_ucr,
            "net_ucr": credits.net_ucr,
            "earned_unit": earned_unit,
            "spent_unit": spent_unit,
            "net_unit": net_unit,
            "record_count": credits.record_count,
            "last_at": credits.last_at,
            "journal_seq_ok": credits.seq_monotonic,
        },
        // EVM settlement balance
        "evm": evm,
    })
}

async fn live_metrics(State(s): State<AppState>, _auth: BearerToken) -> Json<Value> {
    Json(metrics_snapshot(&s.root).await)
}

async fn metrics_stream(State(s): State<AppState>, _auth: BearerToken) -> Response {
    let snapshot = metrics_snapshot(&s.root).await;
    let data = serde_json::to_string(&snapshot).unwrap_or_default();
    let events: Vec<Result<Event, std::convert::Infallible>> =
        vec![Ok(Event::default().event("metrics").data(data))];
    Sse::new(stream::iter(events))
        .keep_alive(KeepAlive::default())
        .into_response()
}

// ── Time-series endpoint ───────────────────────────────────────────────────────

/// Query parameters for `GET /api/metrics/timeseries`.
#[derive(Deserialize)]
struct TimeseriesQuery {
    /// Maximum number of trailing data points to return per series.
    /// Defaults to 500. Pass 0 to request all points (use with caution on long-running daemons).
    #[serde(default = "default_ts_limit")]
    limit: usize,
}

fn default_ts_limit() -> usize {
    500
}

/// `GET /api/metrics/timeseries?limit=N`
///
/// Returns time-ordered arrays ready for chart consumption:
/// - `cost`   — per-call and cumulative USD cost + savings percentage
/// - `ledger` — per-event UCR delta and running balance
///
/// Each point carries a `t` field (`written_at` from the JSONL journal, Unix seconds
/// as a string) so a frontend chart library can plot against wall time.
async fn timeseries(
    State(s): State<AppState>,
    Query(q): Query<TimeseriesQuery>,
    _auth: BearerToken,
) -> Json<Value> {
    let cost = state_reader::read_cost_series(&s.root, q.limit);
    let ledger = state_reader::read_ledger_series(&s.root, q.limit);
    Json(json!({
        "cost": cost,
        "ledger": ledger,
    }))
}

// ── Tests ──────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_token_balance_whole_number() {
        // 1 token with 18 decimals
        assert_eq!(
            format_token_balance(1_000_000_000_000_000_000u128),
            "1.000000"
        );
    }

    #[test]
    fn format_token_balance_zero() {
        assert_eq!(format_token_balance(0), "0.000000");
    }

    #[test]
    fn format_token_balance_fractional() {
        // 1.5 tokens
        assert_eq!(
            format_token_balance(1_500_000_000_000_000_000u128),
            "1.500000"
        );
    }

    #[tokio::test]
    async fn evm_balance_snapshot_not_configured_when_no_env() {
        // Ensure vars are not set in test environment.
        std::env::remove_var("URACE_EVM_RPC_URL");
        std::env::remove_var("URACE_EVM_CONTRACT_ADDR");
        std::env::remove_var("URACE_EVM_OWNER_ADDR");
        let snap = evm_balance_snapshot().await;
        assert_eq!(snap["status"], "not_configured");
    }
}
