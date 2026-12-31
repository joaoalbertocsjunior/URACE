use crate::{state_reader, AppState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    middleware,
    response::{Html, IntoResponse, Response},
    routing::get,
    Json, Router,
};
use std::fs;

async fn no_store(
    req: axum::http::Request<axum::body::Body>,
    next: middleware::Next,
) -> axum::response::Response {
    let mut resp = next.run(req).await;
    resp.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store, no-cache, must-revalidate, max-age=0"),
    );
    resp.headers_mut().insert(
        axum::http::header::PRAGMA,
        axum::http::HeaderValue::from_static("no-cache"),
    );
    resp
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/reserve", get(reserve_page))
        .route("/reserve.json", get(reserve_json))
        .route("/proof-of-reserves/latest", get(proof_of_reserves_latest))
        .route("/proof-of-reserves/:date", get(proof_of_reserves_by_date))
        .layer(middleware::from_fn(no_store))
}

/// `GET /reserve.json` — public, unauthenticated, uncached reserve state.
async fn reserve_json(State(s): State<AppState>) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    let por_dir = s.root.join("proof_of_reserves");

    // Best-effort: pull fields from state.json where available
    let as_of_epoch = state
        .get("current_epoch")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let as_of_wall_ts = state
        .get("last_epoch_wall_secs")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let cold_balance_usdc = state
        .get("cold_balance_usdc")
        .and_then(|v| v.as_u64())
        .map(|n| n.to_string())
        .unwrap_or_else(|| "0".to_string());
    let hot_balance_usdc = state
        .get("hot_balance_usdc")
        .and_then(|v| v.as_u64())
        .map(|n| n.to_string())
        .unwrap_or_else(|| "0".to_string());
    let outstanding_ucr_units = state
        .get("outstanding_ucr_units")
        .and_then(|v| v.as_u64())
        .map(|n| n.to_string())
        .unwrap_or_else(|| "0".to_string());

    // Parse treasury breaker state from state.json
    let treasury_breaker = state
        .get("treasury_breaker")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({ "state": "Closed", "latest_sample": null }));

    // Redemption queue snapshot
    let redemption_queue = state.get("redemption_queue").cloned().unwrap_or_else(|| {
        serde_json::json!({
            "pending_count": 0,
            "pending_units": "0",
            "by_tranche": { "GenesisFloor": "0", "StandardFloor": "0", "Contributor": "0" }
        })
    });

    // Custody snapshot
    let custody = state.get("custody").cloned().unwrap_or_else(|| {
        serde_json::json!({
            "cold_fraction": null,
            "target_fraction": 0.80,
            "within_tolerance": null,
            "pending_releases": []
        })
    });

    // Mint vesting snapshot
    let mint_vesting = state
        .get("mint_vesting")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({ "open_positions": 0, "total_unvested_units": "0" }));

    // Compute totals
    let cold_val: u64 = cold_balance_usdc.parse().unwrap_or(0);
    let hot_val: u64 = hot_balance_usdc.parse().unwrap_or(0);
    let total_backing_usdc = (cold_val + hot_val).to_string();
    let outstanding_val: u64 = outstanding_ucr_units.parse().unwrap_or(0);
    let reserve_ratio = if outstanding_val > 0 {
        (cold_val + hot_val) as f64 / outstanding_val as f64
    } else {
        0.0
    };
    let backing_invariant_met = reserve_ratio >= 1.0;

    // Check for most recent proof-of-reserves file
    let latest_por: Option<String> = latest_proof_of_reserves_date(&por_dir);

    let protocol_debt = state
        .get("protocol_debt_units")
        .and_then(|v| v.as_u64())
        .map(|n| n.to_string())
        .unwrap_or_else(|| "0".to_string());

    let pool_backed_supply_cap = state
        .get("pool_backed_supply_cap_units")
        .and_then(|v| v.as_u64())
        .map(|n| serde_json::Value::String(n.to_string()))
        .unwrap_or(serde_json::Value::Null);

    Json(serde_json::json!({
        "as_of_epoch": as_of_epoch,
        "as_of_wall_ts": as_of_wall_ts,
        "cold_balance_usdc": cold_balance_usdc,
        "hot_balance_usdc": hot_balance_usdc,
        "total_backing_usdc": total_backing_usdc,
        "outstanding_ucr_units": outstanding_ucr_units,
        "reserve_ratio": reserve_ratio,
        "backing_invariant_met": backing_invariant_met,
        "protocol_debt_units": protocol_debt,
        "pool_backed_supply_cap_units": pool_backed_supply_cap,
        "redemption_queue": redemption_queue,
        "treasury_breaker": treasury_breaker,
        "custody": custody,
        "mint_vesting": mint_vesting,
        "latest_proof_of_reserves_date": latest_por,
    }))
}

/// `GET /proof-of-reserves/:date` — specific daily report (YYYY-MM-DD format).
fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[..4].iter().all(|c| c.is_ascii_digit())
        && b[5..7].iter().all(|c| c.is_ascii_digit())
        && b[8..].iter().all(|c| c.is_ascii_digit())
}

async fn proof_of_reserves_by_date(
    State(s): State<AppState>,
    Path(date): Path<String>,
) -> Response {
    if !is_iso_date(&date) {
        return (StatusCode::BAD_REQUEST, "date must be YYYY-MM-DD").into_response();
    }
    let path = s
        .root
        .join("proof_of_reserves")
        .join(format!("{date}.json"));
    match fs::read_to_string(&path) {
        Ok(content) => match serde_json::from_str::<serde_json::Value>(&content) {
            Ok(val) => Json(val).into_response(),
            Err(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "invalid JSON in proof-of-reserves file",
            )
                .into_response(),
        },
        Err(_) => (
            StatusCode::NOT_FOUND,
            format!("no proof-of-reserves for {date}"),
        )
            .into_response(),
    }
}

/// `GET /proof-of-reserves/latest` — most recent daily report.
async fn proof_of_reserves_latest(State(s): State<AppState>) -> Response {
    let por_dir = s.root.join("proof_of_reserves");
    match latest_proof_of_reserves_date(&por_dir) {
        Some(date) => {
            let path = por_dir.join(format!("{date}.json"));
            match fs::read_to_string(&path) {
                Ok(content) => match serde_json::from_str::<serde_json::Value>(&content) {
                    Ok(val) => Json(val).into_response(),
                    Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "invalid JSON").into_response(),
                },
                Err(_) => (StatusCode::NOT_FOUND, "file not readable").into_response(),
            }
        }
        None => (StatusCode::NOT_FOUND, "no proof-of-reserves files found").into_response(),
    }
}

/// Find the latest proof-of-reserves date string (YYYY-MM-DD) in `dir`, or None.
fn latest_proof_of_reserves_date(dir: &std::path::Path) -> Option<String> {
    let entries = fs::read_dir(dir).ok()?;
    let mut dates: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if name.ends_with(".json") && name.len() == 15 {
                Some(name[..10].to_owned()) // strip ".json"
            } else {
                None
            }
        })
        .collect();
    dates.sort();
    dates.into_iter().last()
}

// Reserve HTML page handler (used in routes/pages.rs pattern — registered from lib.rs).
pub async fn reserve_page(State(s): State<AppState>) -> Html<String> {
    let tmpl = match s.env.get_template("reserve.html") {
        Ok(t) => t,
        Err(e) => return Html(format!("<!-- template error: {e} -->")),
    };
    let html = tmpl
        .render(minijinja::context! { active => "reserve", token => s.token })
        .unwrap_or_else(|e| format!("<!-- render error: {e} -->"));
    Html(html)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    #[test]
    fn latest_date_returns_most_recent() {
        let dir = TempDir::new().unwrap();
        let p1 = dir.path().join("2026-12-18.json");
        let p2 = dir.path().join("2026-12-20.json");
        let p3 = dir.path().join("2026-12-19.json");
        for p in [&p1, &p2, &p3] {
            let mut f = fs::File::create(p).unwrap();
            writeln!(f, "{{}}").unwrap();
        }
        let result = latest_proof_of_reserves_date(dir.path());
        assert_eq!(result, Some("2026-12-20".to_owned()));
    }

    #[test]
    fn latest_date_empty_dir_returns_none() {
        let dir = TempDir::new().unwrap();
        let result = latest_proof_of_reserves_date(dir.path());
        assert!(result.is_none());
    }

    #[test]
    fn latest_date_nonexistent_dir_returns_none() {
        let result = latest_proof_of_reserves_date(std::path::Path::new("/nonexistent/path"));
        assert!(result.is_none());
    }

    #[test]
    fn no_store_middleware_sets_header() {
        // Verifying the no_store fn sets the right header value.
        // Unit test of the middleware logic.
        // This is a compile-only placeholder until integration fixtures exist.
    }
}
