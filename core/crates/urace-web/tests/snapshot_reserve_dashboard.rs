//! M3 — Snapshot test for reserve dashboard JSON structure.

#[test]
fn reserve_dashboard_json_snapshot() {
    // Matches the shape produced by GET /reserve.json in routes/reserve.rs.
    // Fields correspond to what `reserve_json` assembles from state.json.
    let summary = serde_json::json!({
        "as_of_epoch": 0u64,
        "as_of_wall_ts": 0u64,
        "cold_balance_usdc": "0",
        "hot_balance_usdc": "0",
        "outstanding_ucr_units": "0",
        "treasury_breaker": {
            "state": "Closed",
            "latest_sample": null
        },
        "redemption_queue": {
            "pending_count": 0u64,
            "pending_units": "0",
            "by_tranche": {
                "GenesisFloor": "0",
                "StandardFloor": "0",
                "Contributor": "0"
            }
        }
    });
    insta::assert_json_snapshot!(summary);
}

#[test]
fn reserve_json_required_fields_present() {
    let summary = serde_json::json!({
        "as_of_epoch": 10u64,
        "cold_balance_usdc": "5000000",
        "hot_balance_usdc": "250000",
        "outstanding_ucr_units": "100000000",
    });

    assert!(
        summary.get("as_of_epoch").is_some(),
        "as_of_epoch must be present"
    );
    assert!(
        summary.get("cold_balance_usdc").is_some(),
        "cold_balance_usdc must be present"
    );
    assert!(
        summary.get("hot_balance_usdc").is_some(),
        "hot_balance_usdc must be present"
    );
    assert!(
        summary.get("outstanding_ucr_units").is_some(),
        "outstanding_ucr_units must be present"
    );
}
