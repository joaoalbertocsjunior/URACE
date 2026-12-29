use urace_p2p::kademlia::KademliaTable;

#[test]
fn dht_feature_lookup_roundtrip() {
    let mut table = KademliaTable::new("peer-a");

    let key = "feature:planning";
    let value = serde_json::json!({ "peer_id": "peer-b", "bid_usd": 0.005 }).to_string();

    // Store and immediately retrieve.
    table.store(key, &value);
    let retrieved = table.get(key).expect("stored value must be retrievable");

    let parsed: serde_json::Value = serde_json::from_str(retrieved).unwrap();
    assert_eq!(parsed["peer_id"].as_str().unwrap(), "peer-b");
    assert!((parsed["bid_usd"].as_f64().unwrap() - 0.005).abs() < 1e-9);
}

#[test]
fn dht_missing_key_returns_none() {
    let table = KademliaTable::new("peer-a");
    assert!(table.get("feature:nonexistent").is_none());
}

#[test]
fn dht_store_overwrites_existing_key() {
    let mut table = KademliaTable::new("peer-a");
    table.store(
        "feature:planning",
        r#"{"peer_id":"peer-b","bid_usd":0.005}"#,
    );
    table.store(
        "feature:planning",
        r#"{"peer_id":"peer-c","bid_usd":0.003}"#,
    );

    let v: serde_json::Value =
        serde_json::from_str(table.get("feature:planning").unwrap()).unwrap();
    assert_eq!(
        v["peer_id"].as_str().unwrap(),
        "peer-c",
        "overwrite must win"
    );
}
