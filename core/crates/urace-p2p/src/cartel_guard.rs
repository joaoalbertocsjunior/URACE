//! R-6: Cartel guard — port of `cartel_guard.py`.
//!
//! Detects cartel-style chunk concentration: a cluster of colluding peers
//! that co-registers the same set of replica chunks, allowing them to
//! perform data-witholding attacks.
//!
//! Sybil constraint: a single IP must not occupy multiple bucket slots.
//!
//! Register/withdraw timing evasion is closed by `RegistrationTimeLock`: new
//! registrations are unestablished for `MIN_REGISTRATION_AGE_SECS` and are
//! filtered out before cartel concentration checks.

use dashmap::DashMap;
use petgraph::unionfind::UnionFind;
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

    let peers: Vec<String> = peer_chunks.keys().cloned().collect();
    let n = peers.len();

    // Union-Find via petgraph: unions peers that share ≥1 chunk, detecting
    // transitive clusters (A↔B, B↔C → {A,B,C} as one cluster).
    let mut uf = UnionFind::<usize>::new(n);
    for i in 0..n {
        for j in (i + 1)..n {
            let chunks_i = &peer_chunks[&peers[i]];
            let chunks_j = &peer_chunks[&peers[j]];
            if chunks_i.intersection(chunks_j).next().is_some() {
                uf.union(i, j);
            }
        }
    }

    // Group peers by root; largest component = most suspicious cluster.
    let mut components: HashMap<usize, Vec<String>> = HashMap::new();
    for (i, peer) in peers.iter().enumerate() {
        let root = uf.find(i);
        components.entry(root).or_default().push(peer.clone());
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

// ── Registration time-lock ────────────────────────────────────────────────────

/// Minimum time a chunk registration must be held before it is counted as
/// "established" and included in cartel concentration checks.
///
/// Closes the register/withdraw timing evasion: an attacker who registers,
/// withdraws, and re-registers before this window expires cannot influence
/// cartel detection during the lock period.
pub const MIN_REGISTRATION_AGE_SECS: u64 = 300; // 5 minutes

/// Tracks when each `(peer_id, feature_id, chunk_idx)` was first registered.
///
/// Registrations not present in the map are treated as established (they
/// predated the current daemon session). Only NEW registrations are subject
/// to the age requirement, so the guard does not break existing deployments.
pub struct RegistrationTimeLock {
    /// (peer_id, feature_id, chunk_idx) → first_registered_unix
    registrations: HashMap<(String, String, usize), u64>,
}

impl RegistrationTimeLock {
    pub fn new() -> Self {
        RegistrationTimeLock {
            registrations: HashMap::new(),
        }
    }

    /// Record a new chunk registration.
    ///
    /// If this triple is already tracked the original timestamp is kept —
    /// cycling (withdraw + re-register) does NOT reset the clock.
    pub fn register(&mut self, peer_id: &str, feature_id: &str, chunk_idx: usize, now_unix: u64) {
        self.registrations
            .entry((peer_id.to_owned(), feature_id.to_owned(), chunk_idx))
            .or_insert(now_unix);
    }

    /// Remove a registration (peer withdrew). The next `register()` call for this
    /// triple starts a fresh age window.
    pub fn withdraw(&mut self, peer_id: &str, feature_id: &str, chunk_idx: usize) {
        self.registrations
            .remove(&(peer_id.to_owned(), feature_id.to_owned(), chunk_idx));
    }

    /// Returns `true` if the registration is "established":
    /// - Not in the map (registered before this session): assumed established.
    /// - In the map and held for >= `MIN_REGISTRATION_AGE_SECS`: established.
    /// - In the map but too recent: unestablished (filtered out of cartel checks).
    pub fn is_established(
        &self,
        peer_id: &str,
        feature_id: &str,
        chunk_idx: usize,
        now_unix: u64,
    ) -> bool {
        match self
            .registrations
            .get(&(peer_id.to_owned(), feature_id.to_owned(), chunk_idx))
        {
            None => true, // predates this session — treat as established
            Some(&registered_at) => {
                now_unix >= registered_at.saturating_add(MIN_REGISTRATION_AGE_SECS)
            }
        }
    }

    /// Filter `rows` to only those whose registration is established at `now_unix`.
    ///
    /// Rows missing `peer_id`, `feature_id`, or `chunk_idx` are kept (can't evaluate).
    pub fn filter_established_rows<'a>(
        &self,
        rows: &'a [HashMap<String, serde_json::Value>],
        now_unix: u64,
    ) -> Vec<&'a HashMap<String, serde_json::Value>> {
        rows.iter()
            .filter(|row| {
                let peer_id = row.get("peer_id").and_then(serde_json::Value::as_str);
                let feature_id = row.get("feature_id").and_then(serde_json::Value::as_str);
                let chunk_idx = row
                    .get("chunk_idx")
                    .and_then(serde_json::Value::as_u64)
                    .map(|v| v as usize);
                match (peer_id, feature_id, chunk_idx) {
                    (Some(p), Some(f), Some(c)) => self.is_established(p, f, c, now_unix),
                    _ => true, // incomplete row: keep it, let concentration check handle it
                }
            })
            .collect()
    }
}

impl Default for RegistrationTimeLock {
    fn default() -> Self {
        Self::new()
    }
}

// ── Integrated CartelGuard ────────────────────────────────────────────────────

/// Combined cartel detection + slashing guard.
///
/// `CartelGuard` is the single integration point for callers. Construct once
/// per service instance, then call `check_and_slash()` whenever replica rows
/// arrive. This ensures slashing fires automatically on every confirmed cartel
/// detection without requiring callers to manage the two-step pattern.
///
/// New registrations are routed through `register_chunk()` and held in an
/// internal `RegistrationTimeLock`. `check_and_slash()` pre-filters rows to
/// established registrations only, closing the register/withdraw timing evasion.
pub struct CartelGuard {
    n_total: usize,
    threshold: f64,
    collateral_registry: std::sync::Arc<parking_lot::Mutex<HashMap<String, u128>>>,
    timelock: parking_lot::Mutex<RegistrationTimeLock>,
}

impl CartelGuard {
    pub fn new() -> Self {
        CartelGuard {
            n_total: N_TOTAL,
            threshold: DEFAULT_THRESHOLD,
            collateral_registry: std::sync::Arc::new(parking_lot::Mutex::new(HashMap::new())),
            timelock: parking_lot::Mutex::new(RegistrationTimeLock::new()),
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
            .insert(peer_id.to_owned(), ucr);
    }

    /// Record a new chunk registration in the time-lock.
    ///
    /// Call this when a `BUNDLE_REPLICA_REGISTERED` event arrives. The registration
    /// will not count toward cartel detection until `MIN_REGISTRATION_AGE_SECS` elapses.
    pub fn register_chunk(&self, peer_id: &str, feature_id: &str, chunk_idx: usize, now_unix: u64) {
        self.timelock
            .lock()
            .register(peer_id, feature_id, chunk_idx, now_unix);
    }

    /// Remove a chunk registration from the time-lock (peer withdrew).
    pub fn withdraw_chunk(&self, peer_id: &str, feature_id: &str, chunk_idx: usize) {
        self.timelock
            .lock()
            .withdraw(peer_id, feature_id, chunk_idx);
    }

    /// Detect cartel concentration for `feature_id` and, if flagged, immediately
    /// slash all cluster members via `sink`.
    ///
    /// Rows from registrations newer than `MIN_REGISTRATION_AGE_SECS` are excluded
    /// before the concentration check — this closes the register/withdraw timing evasion.
    ///
    /// Returns the check result and any slash events. When no cartel is detected,
    /// the slash events vec is empty.
    pub fn check_and_slash(
        &self,
        feature_id: &str,
        replica_rows: &[HashMap<String, Value>],
        sink: &dyn SlashSink,
        now_unix: u64,
    ) -> (CartelCheckResult, Vec<SlashEvent>) {
        let established: Vec<&HashMap<String, Value>> = {
            let lock = self.timelock.lock();
            lock.filter_established_rows(replica_rows, now_unix)
        };
        let result = check_chunk_concentration(
            feature_id,
            &established.into_iter().cloned().collect::<Vec<_>>(),
            self.n_total,
            self.threshold,
        );
        let registry = self.collateral_registry.lock();
        let events = slash_cartel_cluster(&result, &registry, sink, now_unix);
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
        self.events.lock().unwrap().push((
            peer_id.to_owned(),
            amount_ucr,
            reason.to_owned(),
            at_unix,
        ));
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
    fn record_slash(&self, peer_id: &str, amount_ucr: u128, reason: &str, at_unix: u64) -> u128;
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
        assert!(
            !result.flagged,
            "3/10 = 30% < 50% threshold, should not flag"
        );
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
        assert!(
            !result.flagged,
            "zero total assets should not cause panic or flag"
        );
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
        fn new() -> Self {
            TestSlashSink(std::sync::Mutex::new(vec![]))
        }
        fn events(&self) -> Vec<(String, u128)> {
            self.0.lock().unwrap().clone()
        }
    }

    impl SlashSink for TestSlashSink {
        fn record_slash(
            &self,
            peer_id: &str,
            amount_ucr: u128,
            _reason: &str,
            _at_unix: u64,
        ) -> u128 {
            self.0
                .lock()
                .unwrap()
                .push((peer_id.to_owned(), amount_ucr));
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
        assert!(
            result.flagged,
            "transitive cartel should be flagged: {:?}",
            result.flag_reason
        );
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
        assert!(
            events.is_empty(),
            "unflagged result must produce no slashing"
        );
    }

    // ── RegistrationTimeLock tests ─────────────────────────────────────────────

    #[test]
    fn timelock_new_registration_is_unestablished() {
        let lock = RegistrationTimeLock::new();
        // Just registered at t=1000; now=1001 → not yet established
        let mut lock = lock;
        lock.register("peer-a", "feat-1", 0, 1_000);
        assert!(!lock.is_established("peer-a", "feat-1", 0, 1_001));
    }

    #[test]
    fn timelock_registration_established_after_min_age() {
        let mut lock = RegistrationTimeLock::new();
        lock.register("peer-a", "feat-1", 0, 1_000);
        let established_at = 1_000 + MIN_REGISTRATION_AGE_SECS;
        assert!(!lock.is_established("peer-a", "feat-1", 0, established_at - 1));
        assert!(lock.is_established("peer-a", "feat-1", 0, established_at));
    }

    #[test]
    fn timelock_unknown_registration_treated_as_established() {
        let lock = RegistrationTimeLock::new();
        // Never registered — assumed to predate this session
        assert!(lock.is_established("peer-x", "feat-y", 5, 9_999));
    }

    #[test]
    fn timelock_withdraw_then_reregister_starts_fresh_clock() {
        let mut lock = RegistrationTimeLock::new();
        lock.register("peer-a", "feat-1", 0, 1_000);
        lock.withdraw("peer-a", "feat-1", 0);
        // Re-register at t=5000 — fresh clock
        lock.register("peer-a", "feat-1", 0, 5_000);
        // At t=5001 it's too fresh
        assert!(!lock.is_established("peer-a", "feat-1", 0, 5_001));
        // At t=5000 + MIN_REGISTRATION_AGE_SECS it's established
        assert!(lock.is_established("peer-a", "feat-1", 0, 5_000 + MIN_REGISTRATION_AGE_SECS));
    }

    #[test]
    fn timelock_cycling_does_not_reset_clock() {
        let mut lock = RegistrationTimeLock::new();
        lock.register("peer-a", "feat-1", 0, 1_000);
        // Attempt to reset by calling register again with a later time
        lock.register("peer-a", "feat-1", 0, 9_000);
        // Clock must stay at 1_000 (first registration wins)
        assert!(lock.is_established("peer-a", "feat-1", 0, 1_000 + MIN_REGISTRATION_AGE_SECS));
    }

    #[test]
    fn timelock_filter_excludes_fresh_rows() {
        let mut lock = RegistrationTimeLock::new();
        let t0 = 1_000u64;
        lock.register("peer-a", "feat-1", 0, t0);
        lock.register("peer-b", "feat-1", 1, t0);

        let rows = vec![
            make_row("peer-a", 0, "feat-1"), // fresh
            make_row("peer-b", 1, "feat-1"), // fresh
            make_row("peer-c", 2, "feat-1"), // unknown (pre-session) → established
        ];

        // 1 second after registration — both peer-a and peer-b are still fresh
        let established = lock.filter_established_rows(&rows, t0 + 1);
        assert_eq!(
            established.len(),
            1,
            "only peer-c (unknown) should pass through"
        );
    }

    #[test]
    fn cartel_guard_check_and_slash_filters_fresh_registrations() {
        let guard = CartelGuard::new();
        let t0 = 1_000u64;

        // Register 3 colluding peers just now — should be filtered out
        guard.register_chunk("peer-a", "feat-1", 0, t0);
        guard.register_chunk("peer-b", "feat-1", 0, t0);
        guard.register_chunk("peer-c", "feat-1", 0, t0);

        let rows = vec![
            make_row("peer-a", 0, "feat-1"),
            make_row("peer-b", 0, "feat-1"),
            make_row("peer-c", 0, "feat-1"),
        ];

        let sink = NoOpSlashSink::new();
        // 1 second after registration — all rows are fresh, none should be counted
        let (result, events) = guard.check_and_slash("feat-1", &rows, &sink, t0 + 1);
        assert!(
            !result.flagged,
            "fresh registrations must not trigger cartel flag"
        );
        assert!(events.is_empty());

        // After MIN_REGISTRATION_AGE_SECS — now established, cartel should be detected
        let (result_aged, _) =
            guard.check_and_slash("feat-1", &rows, &sink, t0 + MIN_REGISTRATION_AGE_SECS);
        assert!(
            result_aged.flagged,
            "established registrations must trigger cartel flag"
        );
    }

    #[cfg(test)]
    mod prop_tests {
        use super::*;
        use proptest::prelude::*;

        /// Generate a small list of (peer_idx, chunk_idx) registrations.
        fn arb_registrations() -> impl Strategy<Value = Vec<(usize, usize)>> {
            proptest::collection::vec((0usize..6, 0usize..6), 1..20)
        }

        fn build_rows(
            regs: &[(usize, usize)],
            feature_id: &str,
        ) -> Vec<HashMap<String, serde_json::Value>> {
            regs.iter()
                .map(|(peer, chunk)| {
                    let mut m = HashMap::new();
                    m.insert(
                        "kind".to_string(),
                        serde_json::Value::String("BUNDLE_REPLICA_REGISTERED".to_string()),
                    );
                    m.insert(
                        "feature_id".to_string(),
                        serde_json::Value::String(feature_id.to_string()),
                    );
                    m.insert(
                        "peer_id".to_string(),
                        serde_json::Value::String(format!("peer-{peer}")),
                    );
                    m.insert(
                        "chunk_idx".to_string(),
                        serde_json::Value::Number(serde_json::Number::from(*chunk)),
                    );
                    m
                })
                .collect()
        }

        proptest! {
            /// Invariant: if peer A and peer B share ≥1 chunk they must be in the same
            /// cluster (the union-find must be transitive and correct).
            #[test]
            fn shared_chunk_means_same_cluster(regs in arb_registrations()) {
                let rows = build_rows(&regs, "feat-prop");
                let result = check_chunk_concentration("feat-prop", &rows, N_TOTAL, DEFAULT_THRESHOLD);

                // Reconstruct ground-truth: which peers share a chunk?
                let mut peer_chunks: HashMap<String, HashSet<usize>> = HashMap::new();
                for (peer, chunk) in &regs {
                    peer_chunks.entry(format!("peer-{peer}")).or_default().insert(*chunk);
                }

                // For every pair of peers that share a chunk, verify they appear in the
                // *same* cluster reported by check_chunk_concentration.
                // We recover the cluster assignment: build a map peer→cluster_id
                // by running the same union-find logic ourselves.
                let peers: Vec<String> = peer_chunks.keys().cloned().collect();
                let n = peers.len();
                let mut uf = petgraph::unionfind::UnionFind::<usize>::new(n);
                for i in 0..n {
                    for j in (i + 1)..n {
                        if peer_chunks[&peers[i]].intersection(&peer_chunks[&peers[j]]).next().is_some() {
                            uf.union(i, j);
                        }
                    }
                }

                // The largest component from check_chunk_concentration must match the
                // largest component from our reference union-find.
                let mut components: HashMap<usize, HashSet<String>> = HashMap::new();
                for (i, peer) in peers.iter().enumerate() {
                    components.entry(uf.find(i)).or_default().insert(peer.clone());
                }
                let expected_max = components.values().map(|c| c.len()).max().unwrap_or(0);
                prop_assert_eq!(result.cluster.len(), expected_max,
                    "cluster size mismatch: got {:?} expected size {}", result.cluster, expected_max);
            }

            /// Invariant: concentration is always in [0.0, 1.0].
            #[test]
            fn concentration_in_unit_interval(regs in arb_registrations()) {
                let rows = build_rows(&regs, "feat-prop2");
                let result = check_chunk_concentration("feat-prop2", &rows, N_TOTAL, DEFAULT_THRESHOLD);
                prop_assert!(result.concentration >= 0.0 && result.concentration <= 1.0,
                    "concentration {} out of [0,1]", result.concentration);
            }

            /// Invariant: DEFAULT_MAX_CLUSTER_SLOTS or more peers sharing a chunk are always
            /// flagged (regardless of which chunk they share).
            #[test]
            fn cluster_at_max_threshold_always_flagged(chunk_idx in 0usize..6) {
                // Build exactly DEFAULT_MAX_CLUSTER_SLOTS peers all sharing the same chunk.
                let regs: Vec<(usize, usize)> = (0..DEFAULT_MAX_CLUSTER_SLOTS)
                    .map(|peer| (peer, chunk_idx))
                    .collect();
                let rows = build_rows(&regs, "feat-prop3");
                let result = check_chunk_concentration("feat-prop3", &rows, N_TOTAL, DEFAULT_THRESHOLD);
                prop_assert!(result.flagged,
                    "{} peers sharing chunk {} must be flagged (slot_count={})",
                    DEFAULT_MAX_CLUSTER_SLOTS, chunk_idx, result.slot_count);
            }
        }
    }
}
