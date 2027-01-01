//! E9 — CollusionGraph: cartel + sybil defence.
//!
//! An undirected weighted graph over user pubkeys. Each observed signal
//! between a user-pair adds its configured weight to the edge; a connected
//! component where any pairwise edge meets or exceeds `cartel_threshold`
//! is treated as a single logical identity by the laundering ban
//! (`PaidBuyerRegistry` + mint gate collapse all members into one).
//!
//! The graph is pure-policy: it holds state and answers questions. Side
//! effects (JoinBond slash, denylist entry, appeal-window emission) are
//! owned by the caller once [`check_cartel`] flags a component.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_config::CollusionWeights;

/// Public key of a graph vertex.
pub type UserPubkey = String;

/// Observable signals that link a user pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollusionSignal {
    SharedCustody,
    PayeeOverlap,
    CoFunding,
    RepDrift,
    IpCohort,
    SpiffeIssuer,
}

impl CollusionSignal {
    /// Weight contribution for this signal under the given config.
    pub fn weight(self, w: &CollusionWeights) -> f64 {
        match self {
            Self::SharedCustody => w.shared_custody,
            Self::PayeeOverlap => w.payee_overlap,
            Self::CoFunding => w.co_funding,
            Self::RepDrift => w.rep_drift,
            Self::IpCohort => w.ip_cohort,
            Self::SpiffeIssuer => w.spiffe_issuer,
        }
    }
}

/// Undirected weighted graph of collusion signals.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct CollusionGraph {
    /// Canonicalised unordered pair → accumulated weight. Serialised as a
    /// sorted list because JSON requires string keys (tuple keys break).
    #[serde(with = "edge_serde")]
    edges: BTreeMap<(UserPubkey, UserPubkey), f64>,
    /// Adjacency lookup for BFS.
    neighbours: BTreeMap<UserPubkey, BTreeSet<UserPubkey>>,
}

mod edge_serde {
    use super::{BTreeMap, UserPubkey};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct Edge {
        a: UserPubkey,
        b: UserPubkey,
        w: f64,
    }

    pub fn serialize<S: Serializer>(
        edges: &BTreeMap<(UserPubkey, UserPubkey), f64>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let v: Vec<Edge> = edges
            .iter()
            .map(|((a, b), w)| Edge {
                a: a.clone(),
                b: b.clone(),
                w: *w,
            })
            .collect();
        v.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<BTreeMap<(UserPubkey, UserPubkey), f64>, D::Error> {
        let v: Vec<Edge> = Vec::deserialize(d)?;
        Ok(v.into_iter().map(|e| ((e.a, e.b), e.w)).collect())
    }
}

#[derive(Debug, Error, PartialEq, Clone)]
pub enum CollusionError {
    #[error("self-edge refused: user {0} cannot collude with itself")]
    SelfEdge(UserPubkey),
}

/// Flag returned by [`CollusionGraph::check_cartel`].
#[derive(Debug, Clone, PartialEq)]
pub struct CartelFinding {
    /// All members of the component the subject belongs to.
    pub component: Vec<UserPubkey>,
    /// Maximum pairwise edge weight observed inside the component.
    pub max_pairwise_weight: f64,
}

fn canonical_pair(a: &str, b: &str) -> (UserPubkey, UserPubkey) {
    if a <= b {
        (a.to_owned(), b.to_owned())
    } else {
        (b.to_owned(), a.to_owned())
    }
}

impl CollusionGraph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a signal between `u1` and `u2`. Adds the signal's weight to
    /// the existing edge (new edge if none exists).
    pub fn record_signal(
        &mut self,
        u1: &str,
        u2: &str,
        signal: CollusionSignal,
        weights: &CollusionWeights,
    ) -> Result<(), CollusionError> {
        if u1 == u2 {
            return Err(CollusionError::SelfEdge(u1.to_owned()));
        }
        let pair = canonical_pair(u1, u2);
        let delta = signal.weight(weights);
        *self.edges.entry(pair).or_default() += delta;
        self.neighbours
            .entry(u1.to_owned())
            .or_default()
            .insert(u2.to_owned());
        self.neighbours
            .entry(u2.to_owned())
            .or_default()
            .insert(u1.to_owned());
        Ok(())
    }

    /// Edge weight between two users (0.0 when no edge exists).
    pub fn edge_weight(&self, u1: &str, u2: &str) -> f64 {
        if u1 == u2 {
            return 0.0;
        }
        *self.edges.get(&canonical_pair(u1, u2)).unwrap_or(&0.0)
    }

    /// Connected component containing `user`, sorted lexicographically.
    pub fn connected_component(&self, user: &str) -> Vec<UserPubkey> {
        let mut seen: BTreeSet<UserPubkey> = BTreeSet::new();
        if !self.neighbours.contains_key(user) {
            seen.insert(user.to_owned());
            return seen.into_iter().collect();
        }
        let mut q: VecDeque<UserPubkey> = VecDeque::new();
        q.push_back(user.to_owned());
        seen.insert(user.to_owned());
        while let Some(cur) = q.pop_front() {
            if let Some(adj) = self.neighbours.get(&cur) {
                for n in adj {
                    if seen.insert(n.clone()) {
                        q.push_back(n.clone());
                    }
                }
            }
        }
        seen.into_iter().collect()
    }

    /// Maximum pairwise edge weight observed inside `user`'s component.
    pub fn max_pairwise_weight_in_component(&self, user: &str) -> f64 {
        let comp = self.connected_component(user);
        let mut max = 0.0_f64;
        for i in 0..comp.len() {
            for j in (i + 1)..comp.len() {
                let w = self.edge_weight(&comp[i], &comp[j]);
                if w > max {
                    max = w;
                }
            }
        }
        max
    }

    /// Flag the component as a cartel when the strongest pairwise edge meets
    /// `weights.cartel_threshold` (within `cartel_fp_tolerance`). Returns
    /// `None` for a clean component.
    pub fn check_cartel(&self, user: &str, weights: &CollusionWeights) -> Option<CartelFinding> {
        let max_w = self.max_pairwise_weight_in_component(user);
        // FP tolerance subtracts from the threshold so edges just under the
        // nominal threshold still trip inside the operator's slack window.
        let effective = weights.cartel_threshold - weights.cartel_fp_tolerance;
        if max_w >= effective {
            Some(CartelFinding {
                component: self.connected_component(user),
                max_pairwise_weight: max_w,
            })
        } else {
            None
        }
    }

    /// Total distinct edges in the graph (metrics / audit).
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weights() -> CollusionWeights {
        CollusionWeights::default()
    }

    #[test]
    fn e9_record_single_signal_accumulates_weight() {
        let mut g = CollusionGraph::new();
        g.record_signal("alice", "bob", CollusionSignal::IpCohort, &weights())
            .unwrap();
        assert!((g.edge_weight("alice", "bob") - 0.15).abs() < 1e-9);
        assert!((g.edge_weight("bob", "alice") - 0.15).abs() < 1e-9);
    }

    #[test]
    fn e9_repeat_signals_sum_weights() {
        let mut g = CollusionGraph::new();
        let w = weights();
        g.record_signal("alice", "bob", CollusionSignal::IpCohort, &w)
            .unwrap();
        g.record_signal("alice", "bob", CollusionSignal::PayeeOverlap, &w)
            .unwrap();
        // 0.15 + 0.30 = 0.45
        assert!((g.edge_weight("alice", "bob") - 0.45).abs() < 1e-9);
    }

    #[test]
    fn e9_self_edge_refused() {
        let mut g = CollusionGraph::new();
        let got = g.record_signal("alice", "alice", CollusionSignal::IpCohort, &weights());
        assert_eq!(got, Err(CollusionError::SelfEdge("alice".into())));
    }

    #[test]
    fn e9_connected_component_via_transitive_edges() {
        let mut g = CollusionGraph::new();
        let w = weights();
        g.record_signal("alice", "bob", CollusionSignal::IpCohort, &w)
            .unwrap();
        g.record_signal("bob", "carol", CollusionSignal::IpCohort, &w)
            .unwrap();
        let comp = g.connected_component("alice");
        assert_eq!(
            comp,
            vec!["alice".to_string(), "bob".into(), "carol".into()]
        );
    }

    #[test]
    fn e9_cartel_flagged_at_shared_custody() {
        // Shared custody alone (weight 1.00) exceeds default threshold 0.75.
        let mut g = CollusionGraph::new();
        g.record_signal("alice", "bob", CollusionSignal::SharedCustody, &weights())
            .unwrap();
        let got = g.check_cartel("alice", &weights());
        assert!(got.is_some());
        let f = got.unwrap();
        assert_eq!(f.component, vec!["alice".to_string(), "bob".into()]);
        assert!((f.max_pairwise_weight - 1.00).abs() < 1e-9);
    }

    #[test]
    fn e9_single_weak_signal_below_threshold_not_flagged() {
        // IpCohort alone (0.15) is below threshold 0.75.
        let mut g = CollusionGraph::new();
        g.record_signal("alice", "bob", CollusionSignal::IpCohort, &weights())
            .unwrap();
        assert!(g.check_cartel("alice", &weights()).is_none());
    }

    #[test]
    fn e9_accumulating_signals_cross_threshold() {
        // PayeeOverlap (0.30) + CoFunding (0.25) + RepDrift (0.20) = 0.75 → at threshold.
        let mut g = CollusionGraph::new();
        let w = weights();
        g.record_signal("alice", "bob", CollusionSignal::PayeeOverlap, &w)
            .unwrap();
        g.record_signal("alice", "bob", CollusionSignal::CoFunding, &w)
            .unwrap();
        g.record_signal("alice", "bob", CollusionSignal::RepDrift, &w)
            .unwrap();
        assert!(g.check_cartel("alice", &w).is_some());
    }

    #[test]
    fn e9_fp_tolerance_lets_near_misses_flag() {
        // With FP tolerance 0.05, an edge at 0.70 still flags (threshold - tol = 0.70).
        let mut g = CollusionGraph::new();
        let w = CollusionWeights {
            ip_cohort: 0.70,
            ..CollusionWeights::default()
        };
        g.record_signal("alice", "bob", CollusionSignal::IpCohort, &w)
            .unwrap();
        assert!(g.check_cartel("alice", &w).is_some());
    }

    #[test]
    fn e9_strict_threshold_without_tolerance_is_tight() {
        let mut g = CollusionGraph::new();
        let w = CollusionWeights {
            ip_cohort: 0.70,
            cartel_fp_tolerance: 0.0,
            ..CollusionWeights::default()
        };
        g.record_signal("alice", "bob", CollusionSignal::IpCohort, &w)
            .unwrap();
        assert!(g.check_cartel("alice", &w).is_none());
    }

    #[test]
    fn e9_transitive_component_inherits_max_weight() {
        // alice—bob weak (0.15), bob—carol strong (shared custody 1.00).
        // Checking "alice" picks up the strong edge inside the same component.
        let mut g = CollusionGraph::new();
        let w = weights();
        g.record_signal("alice", "bob", CollusionSignal::IpCohort, &w)
            .unwrap();
        g.record_signal("bob", "carol", CollusionSignal::SharedCustody, &w)
            .unwrap();
        let got = g.check_cartel("alice", &w).unwrap();
        assert_eq!(got.component.len(), 3);
        assert!((got.max_pairwise_weight - 1.00).abs() < 1e-9);
    }

    #[test]
    fn e9_unknown_user_component_is_self_only() {
        let g = CollusionGraph::new();
        let comp = g.connected_component("alice");
        assert_eq!(comp, vec!["alice".to_string()]);
        assert!(g.check_cartel("alice", &weights()).is_none());
    }

    #[test]
    fn e9_serde_roundtrip_preserves_edges() {
        let mut g = CollusionGraph::new();
        let w = weights();
        g.record_signal("alice", "bob", CollusionSignal::SharedCustody, &w)
            .unwrap();
        g.record_signal("bob", "carol", CollusionSignal::CoFunding, &w)
            .unwrap();
        let json = serde_json::to_string(&g).unwrap();
        let back: CollusionGraph = serde_json::from_str(&json).unwrap();
        assert_eq!(back.edge_count(), g.edge_count());
        assert!((back.edge_weight("alice", "bob") - 1.00).abs() < 1e-9);
    }
}
