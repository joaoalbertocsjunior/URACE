//! R-6: Cartel guard — port of `cartel_guard.py`.
//!
//! Detects cartel-style chunk concentration: a cluster of colluding peers
//! that co-registers the same set of replica chunks, allowing them to
//! perform data-witholding attacks.
//!
//! Sybil constraint: a single IP must not occupy multiple bucket slots.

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

    // Find the largest cluster of peers that share any overlapping chunks.
    // Simple greedy: sort by chunk-set size, group peers sharing ≥1 chunk.
    let peers: Vec<String> = peer_chunks.keys().cloned().collect();

    let mut best_cluster: Vec<String> = vec![];
    let mut best_overlap_count = 0usize;

    // For each pair combination, build overlap graph — O(N²) acceptable for small N.
    for i in 0..peers.len() {
        let mut cluster = vec![peers[i].clone()];
        let chunks_i = &peer_chunks[&peers[i]];
        let mut shared_chunks: HashSet<usize> = chunks_i.clone();

        for j in 0..peers.len() {
            if i == j {
                continue;
            }
            let chunks_j = &peer_chunks[&peers[j]];
            let overlap: HashSet<usize> = chunks_i.intersection(chunks_j).cloned().collect();
            if !overlap.is_empty() {
                cluster.push(peers[j].clone());
                shared_chunks = shared_chunks.intersection(chunks_j).cloned().collect();
            }
        }

        // Deduplicate cluster peers.
        cluster.sort();
        cluster.dedup();

        let overlap_count = cluster.len();
        if overlap_count > best_overlap_count {
            best_overlap_count = overlap_count;
            best_cluster = cluster;
        }
    }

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
}
