//! F6 — Bounded queue-slot scarcity on the free (MetaOnly) rail.
//!
//! On the paid rail (`EconomyScope::Required`) scarcity is enforced by
//! price: a buyer who wants faster service outbids. On the free rail there
//! is no price, so without a slot ceiling rep_meta has no economic bite —
//! every peer gets served eventually at the same rate and reputation is
//! cosmetic.
//!
//! F6 installs a per-epoch cap: `max_slots_per_epoch` requests can be
//! served on the free rail. Slots are allocated top-down by `rep_meta`,
//! with a configurable `exploration_bps` of slots reserved for
//! low-reputation peers (deterministic bucket, not RNG — the caller may
//! pre-shuffle for fairness across epochs).
//!
//! Pure-policy: given a set of requests and the cap, return who gets a
//! slot and why. The caller owns the actual queue and admission.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotRequest {
    pub peer_id: String,
    pub rep_meta: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QueueSlotConfig {
    /// Hard cap on slots served per epoch on the free rail.
    pub max_slots_per_epoch: u32,
    /// Share of slots reserved for exploration (served to the bottom of
    /// the rep_meta distribution). 0 = pure meritocratic, 10_000 = pure
    /// exploration. Default 1_000 = 10%.
    pub exploration_bps: u32,
}

impl Default for QueueSlotConfig {
    fn default() -> Self {
        Self {
            max_slots_per_epoch: 100,
            exploration_bps: 1_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AllocationReason {
    ByRep,
    Exploration,
    Denied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allocation {
    pub peer_id: String,
    pub granted: bool,
    pub reason: AllocationReason,
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum QueueSlotError {
    #[error("exploration_bps = {bps} must be ≤ 10_000")]
    OverExplorationBps { bps: u32 },
    #[error("empty peer identifier")]
    EmptyPeer,
    #[error("duplicate peer identifier `{peer}` in request set")]
    DuplicatePeer { peer: String },
}

/// Allocate free-rail slots.
///
/// Policy:
///   1. Validate config and inputs.
///   2. `exploration_slots = floor(max * exploration_bps / 10_000)`.
///   3. `merit_slots = max - exploration_slots`.
///   4. Rank requests by `(rep_meta DESC, peer_id ASC)`.
///   5. Top `merit_slots` → `ByRep` grants.
///   6. Bottom `exploration_slots` of the *remaining* tail → `Exploration`
///      grants (so merit slots still go to the top).
///   7. Everybody else → `Denied`.
///
/// Returns allocations in request-input order.
pub fn allocate_slots(
    requests: &[SlotRequest],
    cfg: &QueueSlotConfig,
) -> Result<Vec<Allocation>, QueueSlotError> {
    if cfg.exploration_bps > 10_000 {
        return Err(QueueSlotError::OverExplorationBps {
            bps: cfg.exploration_bps,
        });
    }
    let mut seen: BTreeMap<&str, ()> = BTreeMap::new();
    for r in requests {
        if r.peer_id.is_empty() {
            return Err(QueueSlotError::EmptyPeer);
        }
        if seen.insert(r.peer_id.as_str(), ()).is_some() {
            return Err(QueueSlotError::DuplicatePeer {
                peer: r.peer_id.clone(),
            });
        }
    }

    let max = cfg.max_slots_per_epoch as usize;
    if max == 0 || requests.is_empty() {
        return Ok(requests
            .iter()
            .map(|r| Allocation {
                peer_id: r.peer_id.clone(),
                granted: false,
                reason: AllocationReason::Denied,
            })
            .collect());
    }

    let exploration_slots = (max as u128 * cfg.exploration_bps as u128 / 10_000) as usize;
    let merit_slots = max.saturating_sub(exploration_slots);

    // Rank by rep_meta DESC, peer_id ASC — deterministic tie-break.
    let mut ranked: Vec<(usize, &SlotRequest)> = requests.iter().enumerate().collect();
    ranked.sort_by(|a, b| {
        b.1.rep_meta
            .cmp(&a.1.rep_meta)
            .then(a.1.peer_id.cmp(&b.1.peer_id))
    });

    // merit: top `merit_slots` of the ranked list.
    // exploration: bottom `exploration_slots` of the remainder.
    let n = ranked.len();
    let merit_take = merit_slots.min(n);
    let remaining = n - merit_take;
    let exploration_take = exploration_slots.min(remaining);

    let mut outcome: BTreeMap<usize, AllocationReason> = BTreeMap::new();
    for (orig_idx, _) in ranked.iter().take(merit_take) {
        outcome.insert(*orig_idx, AllocationReason::ByRep);
    }
    // Exploration takes from the tail of the ranked remainder.
    for (orig_idx, _) in ranked.iter().skip(merit_take).rev().take(exploration_take) {
        outcome.insert(*orig_idx, AllocationReason::Exploration);
    }

    Ok(requests
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let reason = outcome.get(&i).copied().unwrap_or(AllocationReason::Denied);
            Allocation {
                peer_id: r.peer_id.clone(),
                granted: reason != AllocationReason::Denied,
                reason,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(id: &str, r: u64) -> SlotRequest {
        SlotRequest {
            peer_id: id.into(),
            rep_meta: r,
        }
    }

    #[test]
    fn f6_pure_meritocratic_top_wins() {
        let cfg = QueueSlotConfig {
            max_slots_per_epoch: 2,
            exploration_bps: 0,
        };
        let got = allocate_slots(
            &[req("a", 10), req("b", 100), req("c", 50), req("d", 1)],
            &cfg,
        )
        .unwrap();
        // Top 2 by rep: b(100), c(50).
        let granted: Vec<&str> = got
            .iter()
            .filter(|a| a.granted)
            .map(|a| a.peer_id.as_str())
            .collect();
        assert_eq!(granted, vec!["b", "c"]);
        for a in &got {
            if a.granted {
                assert_eq!(a.reason, AllocationReason::ByRep);
            }
        }
    }

    #[test]
    fn f6_exploration_takes_from_tail() {
        // 10 slots, 20% exploration → 8 merit, 2 exploration.
        let cfg = QueueSlotConfig {
            max_slots_per_epoch: 10,
            exploration_bps: 2_000,
        };
        let mut requests = Vec::new();
        for i in 0..20 {
            requests.push(req(&format!("p{:02}", i), (20 - i) as u64 * 10));
        }
        let got = allocate_slots(&requests, &cfg).unwrap();
        let by_rep: usize = got
            .iter()
            .filter(|a| a.reason == AllocationReason::ByRep)
            .count();
        let by_exp: usize = got
            .iter()
            .filter(|a| a.reason == AllocationReason::Exploration)
            .count();
        assert_eq!(by_rep, 8);
        assert_eq!(by_exp, 2);
        // Exploration slots must be the lowest-rep peers.
        let exp_ids: Vec<&str> = got
            .iter()
            .filter(|a| a.reason == AllocationReason::Exploration)
            .map(|a| a.peer_id.as_str())
            .collect();
        assert!(exp_ids.contains(&"p19"));
        assert!(exp_ids.contains(&"p18"));
    }

    #[test]
    fn f6_capacity_binds() {
        let cfg = QueueSlotConfig {
            max_slots_per_epoch: 3,
            exploration_bps: 0,
        };
        let got = allocate_slots(
            &[
                req("a", 1),
                req("b", 2),
                req("c", 3),
                req("d", 4),
                req("e", 5),
            ],
            &cfg,
        )
        .unwrap();
        let granted = got.iter().filter(|a| a.granted).count();
        assert_eq!(granted, 3);
    }

    #[test]
    fn f6_undersupply_everyone_served() {
        let cfg = QueueSlotConfig {
            max_slots_per_epoch: 10,
            exploration_bps: 1_000,
        };
        let got = allocate_slots(&[req("a", 1), req("b", 2)], &cfg).unwrap();
        assert!(got.iter().all(|a| a.granted));
    }

    #[test]
    fn f6_zero_slots_denies_all() {
        let cfg = QueueSlotConfig {
            max_slots_per_epoch: 0,
            exploration_bps: 0,
        };
        let got = allocate_slots(&[req("a", 100)], &cfg).unwrap();
        assert!(!got[0].granted);
        assert_eq!(got[0].reason, AllocationReason::Denied);
    }

    #[test]
    fn f6_tie_break_by_peer_id_ascending() {
        let cfg = QueueSlotConfig {
            max_slots_per_epoch: 1,
            exploration_bps: 0,
        };
        let got = allocate_slots(&[req("b", 5), req("a", 5), req("c", 5)], &cfg).unwrap();
        // All tied at 5, lex smallest wins: "a".
        let granted: Vec<&str> = got
            .iter()
            .filter(|a| a.granted)
            .map(|a| a.peer_id.as_str())
            .collect();
        assert_eq!(granted, vec!["a"]);
    }

    #[test]
    fn f6_pure_exploration_takes_bottom() {
        let cfg = QueueSlotConfig {
            max_slots_per_epoch: 2,
            exploration_bps: 10_000,
        };
        let got = allocate_slots(
            &[req("a", 1), req("b", 100), req("c", 50), req("d", 2)],
            &cfg,
        )
        .unwrap();
        let granted: Vec<&str> = got
            .iter()
            .filter(|a| a.granted)
            .map(|a| a.peer_id.as_str())
            .collect();
        // Bottom two: a(1), d(2).
        assert!(granted.contains(&"a"));
        assert!(granted.contains(&"d"));
    }

    #[test]
    fn f6_empty_requests_yields_empty_output() {
        let cfg = QueueSlotConfig::default();
        let got = allocate_slots(&[], &cfg).unwrap();
        assert!(got.is_empty());
    }

    #[test]
    fn f6_exploration_bps_capped() {
        let cfg = QueueSlotConfig {
            max_slots_per_epoch: 10,
            exploration_bps: 10_001,
        };
        assert!(matches!(
            allocate_slots(&[req("a", 1)], &cfg),
            Err(QueueSlotError::OverExplorationBps { .. })
        ));
    }

    #[test]
    fn f6_empty_peer_rejected() {
        let cfg = QueueSlotConfig::default();
        assert!(matches!(
            allocate_slots(&[req("", 1)], &cfg),
            Err(QueueSlotError::EmptyPeer)
        ));
    }

    #[test]
    fn f6_duplicate_peer_rejected() {
        let cfg = QueueSlotConfig::default();
        assert!(matches!(
            allocate_slots(&[req("a", 1), req("a", 2)], &cfg),
            Err(QueueSlotError::DuplicatePeer { .. })
        ));
    }

    #[test]
    fn f6_merit_slot_zero_all_exploration() {
        // 10 slots, 100% exploration → merit=0, exploration=10. All 5
        // requests served as Exploration.
        let cfg = QueueSlotConfig {
            max_slots_per_epoch: 10,
            exploration_bps: 10_000,
        };
        let got = allocate_slots(
            &[
                req("a", 1),
                req("b", 2),
                req("c", 3),
                req("d", 4),
                req("e", 5),
            ],
            &cfg,
        )
        .unwrap();
        assert!(got.iter().all(|a| a.granted));
        assert!(got
            .iter()
            .all(|a| a.reason == AllocationReason::Exploration));
    }

    #[test]
    fn f6_serde_roundtrip_request() {
        let r = req("alice", 42);
        let json = serde_json::to_string(&r).unwrap();
        let back: SlotRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
    }
}
