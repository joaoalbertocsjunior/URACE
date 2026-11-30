//! M20 — Wash-trade / circular payment detection.
//!
//! Two detection modes:
//! - **Bilateral (A↔B):** `detect_wash_trades()` — fast O(n) bilateral cycle detection.
//! - **N-party rings (A→B→C→…→A):** `detect_collusion_rings()` — DFS-based cycle
//!   detection for multi-hop collusion chains up to `MAX_RING_DEPTH` hops.
//!   Catches 3-party and longer rings that bilateral detection misses.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Sliding-window detection period (1 hour).
pub const WASH_TRADE_WINDOW_SECS: u64 = 3_600;

/// Maximum ring depth for collusion-ring detection (limits DFS search space).
/// A depth of 10 covers any realistic collusion ring while keeping worst-case
/// DFS bounded at O(n^10) — in practice the pruning makes it much cheaper.
pub const MAX_RING_DEPTH: usize = 10;

/// A single peer-to-peer transfer record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferRecord {
    pub from_peer: String,
    pub to_peer: String,
    pub amount_ucr: i64,
    pub at_unix: u64,
}

/// A detected wash-trade pair — both A→B and B→A occurred within the window.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WashTradePair {
    pub peer_a: String,
    pub peer_b: String,
    pub detected_at_unix: u64,
}

/// A detected N-party collusion ring: an ordered cycle A→B→C→…→A within the window.
///
/// `participants` is the cycle in traversal order, starting and ending at the
/// canonical lowest peer_id (lexicographic minimum of the cycle), so the same
/// ring is always represented identically regardless of traversal start point.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct CollusionRing {
    /// Ordered cycle participants (first element is also the implicit last).
    pub participants: Vec<String>,
    pub detected_at_unix: u64,
    pub ring_length: usize,
}

/// Detect circular A→B→A transfers within `WASH_TRADE_WINDOW_SECS`.
///
/// Uses `now_unix` as the reference point; records older than
/// `now_unix - WASH_TRADE_WINDOW_SECS` are ignored.
///
/// Returns one `WashTradePair` per unique unordered pair `{A, B}` where both
/// directions were observed within the window.  The returned list is sorted
/// by `peer_a` for deterministic output.
pub fn detect_wash_trades(records: &[TransferRecord], now_unix: u64) -> Vec<WashTradePair> {

    let cutoff = now_unix.saturating_sub(WASH_TRADE_WINDOW_SECS);

    // Collect the set of directed (from, to) pairs that fall inside the window.
    let mut in_window: HashSet<(String, String)> = HashSet::new();
    for r in records {
        if r.at_unix >= cutoff && r.at_unix <= now_unix {
            in_window.insert((r.from_peer.clone(), r.to_peer.clone()));
        }
    }

    // For every directed pair, check whether the reverse also exists.
    // Track detected unordered pairs via a canonical key to avoid duplicates.
    let mut seen: HashMap<(String, String), bool> = HashMap::new();
    let mut result: Vec<WashTradePair> = Vec::new();

    for (from, to) in &in_window {
        if in_window.contains(&(to.clone(), from.clone())) {
            // Canonical key: smaller peer_id first.
            let key = if from <= to {
                (from.clone(), to.clone())
            } else {
                (to.clone(), from.clone())
            };
            if !seen.contains_key(&key) {
                seen.insert(key.clone(), true);
                result.push(WashTradePair {
                    peer_a: key.0,
                    peer_b: key.1,
                    detected_at_unix: now_unix,
                });
            }
        }
    }

    result.sort_by(|a, b| a.peer_a.cmp(&b.peer_a).then(a.peer_b.cmp(&b.peer_b)));
    result
}

/// Detect N-party collusion rings (A→B→C→…→A) within `WASH_TRADE_WINDOW_SECS`.
///
/// Builds a directed adjacency list from records within the window, then runs
/// DFS from each node to find all simple cycles up to `MAX_RING_DEPTH` hops.
///
/// Each ring is canonicalised (rotated so the lexicographically smallest peer
/// is first) before deduplication, ensuring the same ring is not reported twice
/// regardless of which edge was traversed first.
///
/// **Time complexity:** O(V + E × MAX_RING_DEPTH) where V = unique peers,
/// E = unique directed edges in the window.  Practical networks have sparse
/// transfer graphs so this is fast in practice.
pub fn detect_collusion_rings(
    records: &[TransferRecord],
    now_unix: u64,
) -> Vec<CollusionRing> {
    let cutoff = now_unix.saturating_sub(WASH_TRADE_WINDOW_SECS);

    // Build directed adjacency list from in-window transfers.
    let mut adj: HashMap<String, HashSet<String>> = HashMap::new();
    for r in records {
        if r.at_unix >= cutoff && r.at_unix <= now_unix && r.from_peer != r.to_peer {
            adj.entry(r.from_peer.clone())
                .or_default()
                .insert(r.to_peer.clone());
        }
    }

    let mut rings: HashSet<Vec<String>> = HashSet::new();

    // DFS from each starting node.
    for start in adj.keys() {
        let mut path: Vec<&str> = vec![start.as_str()];
        let mut visited: HashSet<&str> = HashSet::from([start.as_str()]);
        dfs_find_rings(start.as_str(), start.as_str(), &adj, &mut path, &mut visited, &mut rings);
    }

    let mut result: Vec<CollusionRing> = rings
        .into_iter()
        .filter(|r| r.len() >= 3) // rings of length 2 are bilateral (covered by detect_wash_trades)
        .map(|participants| {
            let len = participants.len();
            CollusionRing { participants, detected_at_unix: now_unix, ring_length: len }
        })
        .collect();

    result.sort_by(|a, b| {
        a.ring_length
            .cmp(&b.ring_length)
            .then(a.participants.cmp(&b.participants))
    });
    result
}

/// Recursive DFS helper for cycle detection.
fn dfs_find_rings<'a>(
    start: &'a str,
    current: &'a str,
    adj: &'a HashMap<String, HashSet<String>>,
    path: &mut Vec<&'a str>,
    visited: &mut HashSet<&'a str>,
    rings: &mut HashSet<Vec<String>>,
) {
    if path.len() > MAX_RING_DEPTH {
        return;
    }
    let Some(neighbours) = adj.get(current) else { return };
    for next in neighbours {
        let next_str: &str = next.as_str();
        if next_str == start && path.len() >= 3 {
            // Found a cycle — canonicalise it.
            let cycle: Vec<String> = path.iter().map(|s| s.to_string()).collect();
            let canonical = canonicalise_ring(cycle);
            rings.insert(canonical);
        } else if !visited.contains(next_str) {
            visited.insert(next_str);
            path.push(next_str);
            dfs_find_rings(start, next_str, adj, path, visited, rings);
            path.pop();
            visited.remove(next_str);
        }
    }
}

/// Rotate a cycle so that the lexicographically smallest element is first.
/// This ensures A→B→C and B→C→A and C→A→B all produce the same canonical form.
pub fn canonicalise_ring(mut ring: Vec<String>) -> Vec<String> {
    if ring.is_empty() {
        return ring;
    }
    let min_pos = ring
        .iter()
        .enumerate()
        .min_by_key(|(_, v)| v.as_str())
        .map(|(i, _)| i)
        .unwrap_or(0);
    ring.rotate_left(min_pos);
    ring
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circular_transfer_within_window_is_flagged() {
        let now = 10_000u64;
        let records = vec![
            TransferRecord { from_peer: "A".into(), to_peer: "B".into(), amount_ucr: 100, at_unix: 9_000 },
            TransferRecord { from_peer: "B".into(), to_peer: "A".into(), amount_ucr: 95,  at_unix: 9_500 },
        ];
        let pairs = detect_wash_trades(&records, now);
        assert_eq!(pairs.len(), 1, "one wash-trade pair expected");
        let p = &pairs[0];
        assert_eq!(p.peer_a, "A");
        assert_eq!(p.peer_b, "B");
    }

    #[test]
    fn one_way_transfer_is_not_flagged() {
        let now = 10_000u64;
        let records = vec![
            TransferRecord { from_peer: "A".into(), to_peer: "B".into(), amount_ucr: 100, at_unix: 9_000 },
        ];
        let pairs = detect_wash_trades(&records, now);
        assert!(pairs.is_empty(), "one-way transfer must not trigger wash-trade detection");
    }

    #[test]
    fn transfers_outside_window_not_flagged() {
        let now = 10_000u64;
        // Both legs exist but A→B is outside the 1-hour window.
        let records = vec![
            TransferRecord { from_peer: "A".into(), to_peer: "B".into(), amount_ucr: 100, at_unix: 1_000 }, // older than cutoff
            TransferRecord { from_peer: "B".into(), to_peer: "A".into(), amount_ucr: 95,  at_unix: 9_500 },
        ];
        let pairs = detect_wash_trades(&records, now);
        assert!(pairs.is_empty(), "stale first leg must not form a wash-trade cycle");
    }

    // ── N-party collusion ring tests ──────────────────────────────────────────

    #[test]
    fn three_party_ring_detected() {
        let now = 10_000u64;
        // A→B→C→A
        let records = vec![
            TransferRecord { from_peer: "A".into(), to_peer: "B".into(), amount_ucr: 100, at_unix: 9_000 },
            TransferRecord { from_peer: "B".into(), to_peer: "C".into(), amount_ucr: 95,  at_unix: 9_200 },
            TransferRecord { from_peer: "C".into(), to_peer: "A".into(), amount_ucr: 90,  at_unix: 9_400 },
        ];
        let rings = detect_collusion_rings(&records, now);
        assert_eq!(rings.len(), 1);
        assert_eq!(rings[0].ring_length, 3);
        assert_eq!(rings[0].participants, vec!["A", "B", "C"]);
    }

    #[test]
    fn four_party_ring_detected() {
        let now = 10_000u64;
        let records = vec![
            TransferRecord { from_peer: "A".into(), to_peer: "B".into(), amount_ucr: 100, at_unix: 9_000 },
            TransferRecord { from_peer: "B".into(), to_peer: "C".into(), amount_ucr: 95,  at_unix: 9_100 },
            TransferRecord { from_peer: "C".into(), to_peer: "D".into(), amount_ucr: 90,  at_unix: 9_200 },
            TransferRecord { from_peer: "D".into(), to_peer: "A".into(), amount_ucr: 85,  at_unix: 9_300 },
        ];
        let rings = detect_collusion_rings(&records, now);
        assert_eq!(rings.len(), 1);
        assert_eq!(rings[0].ring_length, 4);
        // canonical: starts at "A" (lexicographic min)
        assert_eq!(rings[0].participants[0], "A");
    }

    #[test]
    fn bilateral_ring_not_returned_by_collusion_detector() {
        // A↔B bilateral should not appear in detect_collusion_rings (ring_length < 3).
        let now = 10_000u64;
        let records = vec![
            TransferRecord { from_peer: "A".into(), to_peer: "B".into(), amount_ucr: 100, at_unix: 9_000 },
            TransferRecord { from_peer: "B".into(), to_peer: "A".into(), amount_ucr: 95,  at_unix: 9_100 },
        ];
        let rings = detect_collusion_rings(&records, now);
        assert!(rings.is_empty(), "bilateral ring must not appear in collusion ring output");
    }

    #[test]
    fn ring_outside_window_not_detected() {
        let now = 10_000u64;
        let records = vec![
            TransferRecord { from_peer: "A".into(), to_peer: "B".into(), amount_ucr: 100, at_unix: 1_000 }, // outside window
            TransferRecord { from_peer: "B".into(), to_peer: "C".into(), amount_ucr: 95,  at_unix: 9_200 },
            TransferRecord { from_peer: "C".into(), to_peer: "A".into(), amount_ucr: 90,  at_unix: 9_400 },
        ];
        let rings = detect_collusion_rings(&records, now);
        assert!(rings.is_empty(), "partial ring (one leg outside window) must not be flagged");
    }

    #[test]
    fn canonical_ring_deduplication() {
        // A→B→C→A and B→C→A→B and C→A→B→C are the same ring — only one result.
        let now = 10_000u64;
        let records = vec![
            TransferRecord { from_peer: "A".into(), to_peer: "B".into(), amount_ucr: 10, at_unix: 9_000 },
            TransferRecord { from_peer: "B".into(), to_peer: "C".into(), amount_ucr: 10, at_unix: 9_100 },
            TransferRecord { from_peer: "C".into(), to_peer: "A".into(), amount_ucr: 10, at_unix: 9_200 },
        ];
        let rings = detect_collusion_rings(&records, now);
        assert_eq!(rings.len(), 1, "same ring from different start nodes must deduplicate");
    }

    #[test]
    fn multiple_independent_pairs_detected_separately() {
        let now = 10_000u64;
        let records = vec![
            TransferRecord { from_peer: "A".into(), to_peer: "B".into(), amount_ucr: 100, at_unix: 9_000 },
            TransferRecord { from_peer: "B".into(), to_peer: "A".into(), amount_ucr: 95,  at_unix: 9_200 },
            TransferRecord { from_peer: "C".into(), to_peer: "D".into(), amount_ucr: 50,  at_unix: 9_100 },
            TransferRecord { from_peer: "D".into(), to_peer: "C".into(), amount_ucr: 48,  at_unix: 9_300 },
            TransferRecord { from_peer: "E".into(), to_peer: "F".into(), amount_ucr: 10,  at_unix: 9_500 },
            // E→F has no return leg
        ];
        let pairs = detect_wash_trades(&records, now);
        assert_eq!(pairs.len(), 2, "two distinct wash-trade pairs expected");
    }
}
