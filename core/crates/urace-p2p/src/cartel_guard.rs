//! R-6: Cartel guard — port of `cartel_guard.py`.
//!
//! Detects cartel-style chunk concentration: a cluster of colluding peers
//! that co-registers the same set of replica chunks, allowing them to
//! perform data-witholding attacks.
//!
//! Sybil constraint: a single IP must not occupy multiple bucket slots.
//!
//! # Known limitation — cartel timing evasion (future milestone)
//!
//! This guard operates on a snapshot of replica registration rows. A sophisticated
//! attacker can register chunks, withdraw before the next detection window, and
//! re-register after — cycling in and out of the detection window without
//! accumulating a concentration flag. Closing this requires real-time prevention
//! (e.g. time-locked registrations, registration mempool monitoring) rather than
//! audit-time detection. This is a future milestone.

use dashmap::DashMap;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// RS erasure parameters (matches Python constants).
pub const N_DATA: usize = 4;
pub const N_PARITY: usize = 2;
pub const N_TOTAL: usize = N_DATA + N_PARITY; // 6

/// A cluster whose concentration exceeds this threshold triggers a cartel flag.
pub const DEFAULT_THRESHOLD: f64 = N_PARITY as f64 / N_TOTAL as f64; // 0.333…

/// Maximum co-registered slots before an automatic flag regardless of concentration.
pub const DEFAULT_MAX_CLUSTER_SLOTS: usize = N_PARITY + 1; // 3

/// Result of a cartel concentration check for a single feature.
#[derive(Debug, Clone)]
pub struct CartelCheckResult {
    pub flagged: bool,
    /// Peer IDs forming the largest suspicious cluster.
    pub cluster: Vec<String>,
    /// Fraction of total slots occupied by the cluster.
    pub concentration: f64,
    pub slot_count: usize,
    pub flag_reason: String,
    pub feature_id: String,
}

/// Check a set of BUNDLE_REPLICA_REGISTERED rows for cartel concentration.
///
/// `replica_rows` is the full audit row slice; this function filters by
/// `kind == "BUNDLE_REPLICA_REGISTERED"` and the given `feature_id`.
///
/// Returns a `CartelCheckResult` — `flagged` is true if concentration exceeds
/// `threshold` or `slot_count >= DEFAULT_MAX_CLUSTER_SLOTS`.
pub fn check_chunk_concentration(
    feature_id: &str,
    replica_rows: &[HashMap<String, Value>],
    n_total: usize,
    threshold: f64,
) -> CartelCheckResult {
    // Filter rows relevant to this feature.
    let relevant: Vec<&HashMap<String, Value>> = replica_rows
        .iter()
        .filter(|row| {
            row.get("kind")
                .and_then(Value::as_str)
                .map(|k| k == "BUNDLE_REPLICA_REGISTERED")
                .unwrap_or(false)
                && row
                    .get("feature_id")
                    .and_then(Value::as_str)
                    .map(|f| f == feature_id)
                    .unwrap_or(false)
        })
        .collect();

    // Build peer → set of chunk indices they registered.
    let mut peer_chunks: HashMap<String, HashSet<usize>> = HashMap::new();
    for row in &relevant {
        let peer_id = match row.get("peer_id").and_then(Value::as_str) {
            Some(p) => p.to_string(),
            None => continue,
        };
        let chunk_idx = match row.get("chunk_idx").and_then(Value::as_u64) {
            Some(i) => i as usize,
            None => continue,
        };
        peer_chunks.entry(peer_id).or_default().insert(chunk_idx);
    }

    if peer_chunks.is_empty() {
        return CartelCheckResult {
            flagged: false,
            cluster: vec![],
            concentration: 0.0,
            slot_count: 0,
            flag_reason: String::new(),
            feature_id: feature_id.to_string(),
        };
    }

    // Union-Find with iterative path compression (halving).
    // This correctly detects transitive clusters: A↔B, B↔C → {A,B,C} as one cluster.
    fn uf_find(parent: &mut Vec<usize>, mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]]; // path halving
            x = parent[x];
        }
        x
    }

    let peers: Vec<String> = peer_chunks.keys().cloned().collect();
    let n = peers.len();

    let mut parent: Vec<usize> = (0..n).collect();
    let mut rank: Vec<usize> = vec![0; n];

    // Union any pair that shares ≥1 chunk (builds transitive clusters).
    for i in 0..n {
        for j in (i + 1)..n {
            let chunks_i = &peer_chunks[&peers[i]];
            let chunks_j = &peer_chunks[&peers[j]];
            if chunks_i.intersection(chunks_j).next().is_some() {
                let ri = uf_find(&mut parent, i);
                let rj = uf_find(&mut parent, j);
                if ri != rj {
                    if rank[ri] < rank[rj] {
                        parent[ri] = rj;
                    } else if rank[ri] > rank[rj] {
                        parent[rj] = ri;
                    } else {
                        parent[rj] = ri;
                        rank[ri] += 1;
                    }
                }
            }
        }
    }

    // Group peers by root; largest component = most suspicious cluster.
    let mut components: HashMap<usize, Vec<String>> = HashMap::new();
    for i in 0..n {
        let root = uf_find(&mut parent, i);
        components.entry(root).or_default().push(peers[i].clone());
    }

    let mut best_cluster: Vec<String> = components
        .into_values()
        .max_by_key(|c| c.len())
        .unwrap_or_default();
    best_cluster.sort();

    let slot_count = best_cluster.len();
    let n_total_safe = if n_total == 0 { N_TOTAL } else { n_total };
    let concentration = slot_count as f64 / n_total_safe as f64;

    let (flagged, flag_reason) = if slot_count >= DEFAULT_MAX_CLUSTER_SLOTS {
        (
            true,
            format!(
                "cluster size {} >= DEFAULT_MAX_CLUSTER_SLOTS {}",
                slot_count, DEFAULT_MAX_CLUSTER_SLOTS
            ),
        )
    } else if concentration > threshold {
        (
            true,
            format!(
                "concentration {:.3} > threshold {:.3}",
                concentration, threshold
            ),
        )
    } else {
        (false, String::new())
    };

    CartelCheckResult {
        flagged,
        cluster: best_cluster,
        concentration,
        slot_count,
        flag_reason,
        feature_id: feature_id.to_string(),
    }
}

/// Sybil guard: prevent a single IP from occupying multiple bucket slots.
///
/// This is a process-local guard — it is NOT serialized or sent over the wire.
pub struct IpBucketGuard {
    /// ip → set of bucket_idx already occupied.
    slots: DashMap<String, HashSet<usize>>,
}

impl IpBucketGuard {
    pub fn new() -> Self {
        IpBucketGuard {
            slots: DashMap::new(),
        }
    }

    /// Returns true and records the slot if the IP has NOT already occupied `bucket_idx`.
    /// Returns false (Sybil rejected) if the IP is already in that bucket.
    pub fn check(&self, ip: &str, bucket_idx: usize) -> bool {
        let mut entry = self.slots.entry(ip.to_string()).or_default();
        if entry.contains(&bucket_idx) {
            return false;
        }
        entry.insert(bucket_idx);
        true
    }

    /// Remove an IP from a bucket slot (e.g., peer left).
    pub fn release(&self, ip: &str, bucket_idx: usize) {
        if let Some(mut entry) = self.slots.get_mut(ip) {
            entry.remove(&bucket_idx);
        }
    }
}

impl Default for IpBucketGuard {
    fn default() -> Self {
        Self::new()
    }
}

// ── Subset overreach detection ────────────────────────────────────────────────

/// Maximum fraction of an asset's subsets a single peer may hold active grants for
/// before triggering an overreach flag.
pub const SUBSET_OVERREACH_THRESHOLD: f64 = 0.5;

/// Minimum number of active grants required before the overreach check applies.
pub const SUBSET_OVERREACH_MIN_GRANTS: usize = 3;

/// Result of a subset overreach detection check.
#[derive(Debug, Clone)]
pub struct SubsetOverreachResult {
    /// True if the peer's grant portfolio exceeds the overreach threshold.
    pub flagged: bool,
    /// Peer whose grants were analysed.
    pub peer_id: String,
    /// Fraction of distinct assets for which the peer holds active grants.
    pub asset_fraction: f64,
    /// Number of distinct assets granted.
    pub granted_assets: usize,
    /// Total assets visible in the grant ledger sample.
    pub total_assets: usize,
    pub flag_reason: String,
}

/// Detect whether a single peer holds an excessive fraction of subset grants
/// across the asset space.
///
/// A peer that holds active grants for more than `SUBSET_OVERREACH_THRESHOLD`
/// fraction of the available assets (and at least `SUBSET_OVERREACH_MIN_GRANTS`)
/// is flagged as a potential data-concentration actor.
///
/// # Arguments
/// - `peer_id`: The peer to audit.
/// - `peer_grant_assets`: Asset IDs for which `peer_id` holds active grants.
/// - `total_asset_count`: Total number of distinct assets in the system.
pub fn detect_subset_overreach(
    peer_id: &str,
    peer_grant_assets: &[String],
    total_asset_count: usize,
) -> SubsetOverreachResult {
    let granted = peer_grant_assets.len();

    if total_asset_count == 0 || granted < SUBSET_OVERREACH_MIN_GRANTS {
        return SubsetOverreachResult {
            flagged: false,
            peer_id: peer_id.to_owned(),
            asset_fraction: 0.0,
            granted_assets: granted,
            total_assets: total_asset_count,
            flag_reason: String::new(),
        };
    }

    let fraction = granted as f64 / total_asset_count as f64;
    let (flagged, flag_reason) = if fraction > SUBSET_OVERREACH_THRESHOLD {
        (
            true,
            format!(
                "peer holds grants for {granted}/{total_asset_count} assets ({:.1}%) > threshold {:.1}%",
                fraction * 100.0,
                SUBSET_OVERREACH_THRESHOLD * 100.0
            ),
        )
    } else {
        (false, String::new())
    };

    SubsetOverreachResult {
        flagged,
        peer_id: peer_id.to_owned(),
        asset_fraction: fraction,
        granted_assets: granted,
        total_assets: total_asset_count,
        flag_reason,
    }
}

/// A detected subset coordination pattern between peers.
#[derive(Debug, Clone)]
pub struct SubsetCoordinationResult {
    pub flagged: bool,
    /// Fingerprints that multiple peers hold grants for simultaneously.
    pub shared_fingerprints: Vec<String>,
    /// Peers involved in the coordination pattern.
    pub involved_peers: Vec<String>,
    pub flag_reason: String,
}

/// Check whether multiple peers hold grants for the same subset fingerprints,
/// indicating potential coordinated data-concentration or sybil behaviour.
///
/// A flag is raised when `min_peer_overlap` or more peers share grants for
/// any single fingerprint.
///
/// # Arguments
/// - `grants`: Slice of `(peer_id, fingerprint_hex)` pairs representing active grants.
/// - `min_peer_overlap`: Minimum number of distinct peers sharing a fingerprint to flag.
pub fn check_subset_coordination(
    grants: &[(String, String)],
    min_peer_overlap: usize,
) -> SubsetCoordinationResult {
    if grants.is_empty() || min_peer_overlap < 2 {
        return SubsetCoordinationResult {
            flagged: false,
            shared_fingerprints: vec![],
            involved_peers: vec![],
            flag_reason: String::new(),
        };
    }

    // fingerprint → set of peer IDs holding grants for it
    let mut fp_peers: HashMap<String, HashSet<String>> = HashMap::new();
    for (peer_id, fingerprint) in grants {
        fp_peers
            .entry(fingerprint.clone())
            .or_default()
            .insert(peer_id.clone());
    }

    let mut shared_fingerprints: Vec<String> = vec![];
    let mut all_involved: HashSet<String> = HashSet::new();

    for (fp, peers) in &fp_peers {
        if peers.len() >= min_peer_overlap {
            shared_fingerprints.push(fp.clone());
            all_involved.extend(peers.iter().cloned());
        }
    }

    shared_fingerprints.sort();
    let mut involved_peers: Vec<String> = all_involved.into_iter().collect();
    involved_peers.sort();

    let flagged = !shared_fingerprints.is_empty();
    let flag_reason = if flagged {
        format!(
            "{} fingerprints shared by >= {} peers: {:?}",
            shared_fingerprints.len(),
            min_peer_overlap,
            shared_fingerprints
        )
    } else {
        String::new()
    };

    SubsetCoordinationResult {
        flagged,
        shared_fingerprints,
        involved_peers,
        flag_reason,
    }
}

// ── Integrated CartelGuard ────────────────────────────────────────────────────

/// Combined cartel detection + slashing guard.
///
/// `CartelGuard` is the single integration point for callers. Construct once
/// per service instance, then call `check_and_slash()` whenever replica rows
/// arrive. This ensures slashing fires automatically on every confirmed cartel
/// detection without requiring callers to manage the two-step pattern.
pub struct CartelGuard {
    n_total: usize,
    threshold: f64,
    collateral_registry: std::sync::Arc<std::sync::Mutex<HashMap<String, u128>>>,
}

impl CartelGuard {
    pub fn new() -> Self {
        CartelGuard {
            n_total: N_TOTAL,
            threshold: DEFAULT_THRESHOLD,
            collateral_registry: std::sync::Arc::new(std::sync::Mutex::new(HashMap::new())),
        }
    }

    pub fn with_threshold(mut self, threshold: f64) -> Self {
        self.threshold = threshold;
        self
    }

    /// Update the collateral balance for a peer.
    pub fn set_collateral(&self, peer_id: &str, ucr: u128) {
        self.collateral_registry
            .lock()
            .unwrap()
            .insert(peer_id.to_owned(), ucr);
    }

    /// Detect cartel concentration for `feature_id` and, if flagged, immediately
    /// slash all cluster members via `sink`.
    ///
    /// Returns the check result and any slash events.  When no cartel is detected,
    /// the slash events vec is empty.
    pub fn check_and_slash(
        &self,
        feature_id: &str,
        replica_rows: &[HashMap<String, Value>],
        sink: &dyn SlashSink,
        now_unix: u64,
    ) -> (CartelCheckResult, Vec<SlashEvent>) {
        let result =
            check_chunk_concentration(feature_id, replica_rows, self.n_total, self.threshold);
        let registry = self.collateral_registry.lock().unwrap();
        let events = slash_cartel_cluster(&result, &*registry, sink, now_unix);
        (result, events)
    }
}

impl Default for CartelGuard {
    fn default() -> Self {
        Self::new()
    }
}

/// A no-op `SlashSink` for use when no ledger is wired.
///
/// Records the slash amount in-memory only — suitable for testing and
/// for deployments that use an external slashing mechanism.
pub struct NoOpSlashSink {
    pub events: std::sync::Mutex<Vec<(String, u128, String, u64)>>,
}

impl NoOpSlashSink {
    pub fn new() -> Self {
        NoOpSlashSink {
            events: std::sync::Mutex::new(vec![]),
        }
    }

    pub fn total_slashed(&self) -> u128 {
        self.events
            .lock()
            .unwrap()
            .iter()
            .map(|(_, amt, _, _)| *amt)
            .sum()
    }
}

impl Default for NoOpSlashSink {
    fn default() -> Self {
        Self::new()
    }
}

impl SlashSink for NoOpSlashSink {
    fn record_slash(&self, peer_id: &str, amount_ucr: u128, reason: &str, at_unix: u64) -> u128 {
        self.events
            .lock()
            .unwrap()
            .push((peer_id.to_owned(), amount_ucr, reason.to_owned(), at_unix));
        amount_ucr
    }
}

// ── Cartel slashing ───────────────────────────────────────────────────────────

/// Cartel slash rate: 25% of collateral per confirmed cartel member.
pub const CARTEL_SLASH_RATE: f64 = 0.25;

/// A cartel slashing event.
#[derive(Debug, Clone)]
pub struct SlashEvent {
    pub peer_id: String,
    /// Amount slashed in UCR base units.
    pub amount_slashed_ucr: u128,
    /// Collateral before slashing.
    pub collateral_before_ucr: u128,
    pub feature_id: String,
    pub reason: String,
    pub at_unix: u64,
}

/// Sink for recording slash events (e.g. to a ledger journal).
///
/// Implementors write the slash to their own storage and return the
/// amount actually slashed.
pub trait SlashSink: Send + Sync {
    /// Record a slash of `amount_ucr` from `peer_id`'s collateral.
    ///
    /// Returns the actual amount slashed (implementors may cap it at the
    /// available collateral balance).
    fn record_slash(
        &self,
        peer_id: &str,
        amount_ucr: u128,
        reason: &str,
        at_unix: u64,
    ) -> u128;
}

/// Apply cartel slashing to all members of a flagged cartel cluster.
///
/// # Arguments
/// - `result`: A `CartelCheckResult` with `flagged == true`.
/// - `collateral_registry`: Maps peer_id → collateral_locked_ucr.
/// - `sink`: Slash sink that persists the slashing events.
/// - `now_unix`: Current UNIX timestamp for the slash records.
///
/// Returns a `Vec<SlashEvent>` for each peer that was slashed.
/// Peers with zero collateral produce a zero-amount event (recorded but harmless).
pub fn slash_cartel_cluster(
    result: &CartelCheckResult,
    collateral_registry: &HashMap<String, u128>,
    sink: &dyn SlashSink,
    now_unix: u64,
) -> Vec<SlashEvent> {
    if !result.flagged {
        return vec![];
    }
    result
        .cluster
        .iter()
        .map(|peer_id| {
            let collateral = *collateral_registry.get(peer_id).unwrap_or(&0);
            let slash_amount = ((collateral as f64) * CARTEL_SLASH_RATE).floor() as u128;
            let reason = format!(
                "cartel cluster confirmed for feature {}: {}",
                result.feature_id, result.flag_reason
            );
            let actually_slashed = sink.record_slash(peer_id, slash_amount, &reason, now_unix);
            SlashEvent {
                peer_id: peer_id.clone(),
                amount_slashed_ucr: actually_slashed,
                collateral_before_ucr: collateral,
                feature_id: result.feature_id.clone(),
                reason: reason.clone(),
                at_unix: now_unix,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_row(peer_id: &str, chunk_idx: u64, feature_id: &str) -> HashMap<String, Value> {
        let mut m = HashMap::new();
        m.insert(
            "kind".into(),
            Value::String("BUNDLE_REPLICA_REGISTERED".into()),
        );
        m.insert("peer_id".into(), Value::String(peer_id.into()));
        m.insert("chunk_idx".into(), Value::Number(chunk_idx.into()));
        m.insert("feature_id".into(), Value::String(feature_id.into()));
        m
    }

    #[test]
    fn test_no_concentration() {
        // 6 distinct peers, each holding 1 chunk.
        let rows: Vec<HashMap<String, Value>> = (0..6u64)
            .map(|i| make_row(&format!("peer-{}", i), i, "feat-1"))
            .collect();
        let result = check_chunk_concentration("feat-1", &rows, N_TOTAL, DEFAULT_THRESHOLD);
        assert!(
            !result.flagged,
            "diverse peers should not be flagged: {:?}",
            result.flag_reason
        );
    }

    #[test]
    fn test_cluster_flagged_by_slot_count() {
        // 3 peers all sharing chunk 0 — slot_count=3 >= DEFAULT_MAX_CLUSTER_SLOTS.
        let rows = vec![
            make_row("peer-a", 0, "feat-2"),
            make_row("peer-b", 0, "feat-2"),
            make_row("peer-c", 0, "feat-2"),
        ];
        let result = check_chunk_concentration("feat-2", &rows, N_TOTAL, DEFAULT_THRESHOLD);
        assert!(result.flagged);
        assert!(result.flag_reason.contains("DEFAULT_MAX_CLUSTER_SLOTS"));
    }

    #[test]
    fn test_ip_bucket_guard_sybil_rejection() {
        let guard = IpBucketGuard::new();
        assert!(guard.check("1.2.3.4", 5), "first entry should succeed");
        assert!(
            !guard.check("1.2.3.4", 5),
            "same IP, same bucket must be rejected"
        );
    }

    #[test]
    fn test_ip_bucket_guard_different_buckets() {
        let guard = IpBucketGuard::new();
        assert!(guard.check("1.2.3.4", 0));
        assert!(
            guard.check("1.2.3.4", 1),
            "different bucket should be allowed"
        );
    }

    #[test]
    fn test_constants() {
        assert_eq!(N_TOTAL, 6);
        assert!((DEFAULT_THRESHOLD - 1.0 / 3.0).abs() < 1e-9);
        assert_eq!(DEFAULT_MAX_CLUSTER_SLOTS, 3);
    }

    // ── Subset overreach ──────────────────────────────────────────────────────

    #[test]
    fn overreach_not_triggered_below_threshold() {
        let assets: Vec<String> = (0..3).map(|i| format!("asset-{i}")).collect();
        let result = detect_subset_overreach("peer-a", &assets, 10);
        assert!(!result.flagged, "3/10 = 30% < 50% threshold, should not flag");
    }

    #[test]
    fn overreach_triggered_above_threshold() {
        let assets: Vec<String> = (0..6).map(|i| format!("asset-{i}")).collect();
        let result = detect_subset_overreach("peer-b", &assets, 10);
        assert!(result.flagged, "6/10 = 60% > 50% threshold, should flag");
    }

    #[test]
    fn overreach_requires_min_grants() {
        // Only 2 grants — below SUBSET_OVERREACH_MIN_GRANTS=3
        let assets: Vec<String> = vec!["asset-0".to_owned(), "asset-1".to_owned()];
        let result = detect_subset_overreach("peer-c", &assets, 2);
        assert!(!result.flagged, "fewer than min_grants should not flag");
    }

    #[test]
    fn overreach_zero_total_assets_safe() {
        let assets: Vec<String> = vec!["asset-0".to_owned()];
        let result = detect_subset_overreach("peer-d", &assets, 0);
        assert!(!result.flagged, "zero total assets should not cause panic or flag");
    }

    // ── Subset coordination ───────────────────────────────────────────────────

    #[test]
    fn coordination_flagged_when_peers_share_fingerprint() {
        let grants = vec![
            ("peer-a".to_owned(), "fp-abc".to_owned()),
            ("peer-b".to_owned(), "fp-abc".to_owned()),
            ("peer-c".to_owned(), "fp-abc".to_owned()),
        ];
        let result = check_subset_coordination(&grants, 3);
        assert!(result.flagged);
        assert!(result.shared_fingerprints.contains(&"fp-abc".to_owned()));
        assert_eq!(result.involved_peers.len(), 3);
    }

    #[test]
    fn coordination_not_flagged_when_no_shared_fingerprint() {
        let grants = vec![
            ("peer-a".to_owned(), "fp-001".to_owned()),
            ("peer-b".to_owned(), "fp-002".to_owned()),
            ("peer-c".to_owned(), "fp-003".to_owned()),
        ];
        let result = check_subset_coordination(&grants, 2);
        assert!(!result.flagged, "all distinct fingerprints should not flag");
    }

    #[test]
    fn coordination_empty_grants_safe() {
        let result = check_subset_coordination(&[], 2);
        assert!(!result.flagged);
    }

    // ── Cartel slashing tests ─────────────────────────────────────────────────

    struct TestSlashSink(std::sync::Mutex<Vec<(String, u128)>>);

    impl TestSlashSink {
        fn new() -> Self { TestSlashSink(std::sync::Mutex::new(vec![])) }
        fn events(&self) -> Vec<(String, u128)> { self.0.lock().unwrap().clone() }
    }

    impl SlashSink for TestSlashSink {
        fn record_slash(&self, peer_id: &str, amount_ucr: u128, _reason: &str, _at_unix: u64) -> u128 {
            self.0.lock().unwrap().push((peer_id.to_owned(), amount_ucr));
            amount_ucr
        }
    }

    #[test]
    fn slash_cartel_cluster_records_events() {
        let rows = vec![
            make_row("peer-a", 0, "feat-slash"),
            make_row("peer-b", 0, "feat-slash"),
            make_row("peer-c", 0, "feat-slash"),
        ];
        let result = check_chunk_concentration("feat-slash", &rows, N_TOTAL, DEFAULT_THRESHOLD);
        assert!(result.flagged, "should be flagged");

        let mut registry = HashMap::new();
        registry.insert("peer-a".to_owned(), 10_000u128);
        registry.insert("peer-b".to_owned(), 8_000u128);
        registry.insert("peer-c".to_owned(), 0u128);

        let sink = TestSlashSink::new();
        let events = slash_cartel_cluster(&result, &registry, &sink, 99_000);

        assert_eq!(events.len(), 3);
        let recorded = sink.events();
        // peer-a: 25% of 10000 = 2500
        let a = recorded.iter().find(|(p, _)| p == "peer-a").unwrap();
        assert_eq!(a.1, 2_500);
        // peer-b: 25% of 8000 = 2000
        let b = recorded.iter().find(|(p, _)| p == "peer-b").unwrap();
        assert_eq!(b.1, 2_000);
        // peer-c: 0 collateral → 0 slashed
        let c = recorded.iter().find(|(p, _)| p == "peer-c").unwrap();
        assert_eq!(c.1, 0);
    }

    #[test]
    fn transitive_cartel_cluster_detected() {
        // A shares chunk 0 with B; B shares chunk 1 with C; A never touches chunk 1.
        // Greedy pairwise misses this. Union-Find correctly unions A, B, C.
        let rows = vec![
            make_row("peer-a", 0, "feat-trans"),
            make_row("peer-b", 0, "feat-trans"),
            make_row("peer-b", 1, "feat-trans"),
            make_row("peer-c", 1, "feat-trans"),
        ];
        let result = check_chunk_concentration("feat-trans", &rows, N_TOTAL, DEFAULT_THRESHOLD);
        // The cluster {a, b, c} has 3 members → slot_count=3 >= DEFAULT_MAX_CLUSTER_SLOTS=3 → flagged
        assert!(result.flagged, "transitive cartel should be flagged: {:?}", result.flag_reason);
        let mut cluster = result.cluster.clone();
        cluster.sort();
        assert_eq!(cluster, vec!["peer-a", "peer-b", "peer-c"]);
    }

    #[test]
    fn slash_cartel_cluster_no_op_on_unflagged() {
        let result = CartelCheckResult {
            flagged: false,
            cluster: vec!["peer-x".to_owned()],
            concentration: 0.1,
            slot_count: 1,
            flag_reason: String::new(),
            feature_id: "feat-noop".to_owned(),
        };
        let registry = HashMap::new();
        let sink = TestSlashSink::new();
        let events = slash_cartel_cluster(&result, &registry, &sink, 1_000);
        assert!(events.is_empty(), "unflagged result must produce no slashing");
    }
}
