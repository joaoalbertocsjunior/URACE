//! G-07 — `PeerAdmissionContract` trait: typed admission policy boundary.
//!
//! # §3.2A ownership invariant
//! Discovering a peer via transport NEVER grants admission. The transport layer must call
//! `evaluate()` before any execution rights are granted. `quarantine()` and `revoke()` are
//! the only paths that temporarily suspend or restore a peer's admission status.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use thiserror::Error;

use crate::cartel_guard::CartelGuard;
use crate::sybil_gate::{SybilAdmissionResult, SybilGate};

// ── CollisionDetector ─────────────────────────────────────────────────────────

/// G-10 — Reputation graph-edge anti-collusion interface.
///
/// Callers supply a concrete detector; `NoOpCollisionDetector` satisfies the
/// interface when no graph data is available.
pub trait CollisionDetector: Send + Sync {
    /// Returns true if peers `a` and `b` share a known reputation graph edge.
    fn shares_edge(&self, a: &str, b: &str) -> bool;
}

pub struct NoOpCollisionDetector;
impl CollisionDetector for NoOpCollisionDetector {
    fn shares_edge(&self, _a: &str, _b: &str) -> bool {
        false
    }
}

// ── Decision types ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdmissionDecision {
    Admitted,
    Denied { reason: String },
    Quarantined { token_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuarantineToken {
    /// UUID v7 (time-ordered)
    pub token_id: String,
    pub peer_id: String,
    pub issued_at_secs: u64,
}

#[derive(Debug, Error)]
pub enum PeerAdmissionError {
    #[error("token {0} not found or already revoked")]
    TokenNotFound(String),
    #[error("peer {0} not currently quarantined")]
    NotQuarantined(String),
}

// ── Trait ─────────────────────────────────────────────────────────────────────

/// Typed admission policy boundary between transport discovery and trust/admission layers.
///
/// # §3.2A ownership invariant
/// Discovering a peer via transport NEVER grants admission. The transport layer calls
/// `evaluate()` before any execution rights are granted. `quarantine()` and `revoke()`
/// are the only paths that temporarily suspend or restore a peer's admission status.
pub trait PeerAdmissionContract: Send + Sync {
    /// Evaluate whether a peer should be admitted.
    ///
    /// Parameters:
    /// - `peer_id`: stable identifier for the peer (public key hash or similar)
    /// - `peer_addr`: network address (used for subnet-based Sybil detection)
    /// - `collateral_ucr`: locked collateral in UCR micro-units
    /// - `now_unix`: current Unix timestamp in seconds
    fn evaluate(
        &self,
        peer_id: &str,
        peer_addr: &str,
        collateral_ucr: u128,
        now_unix: u64,
    ) -> AdmissionDecision;

    /// Place a peer into quarantine. Returns a token for later revocation.
    fn quarantine(&self, peer_id: &str) -> QuarantineToken;

    /// Revoke a quarantine token (re-admit peer). Returns Err if token unknown.
    fn revoke(&self, token: QuarantineToken) -> Result<(), PeerAdmissionError>;
}

// ── Shared quarantine helpers ─────────────────────────────────────────────────

fn new_quarantine_token(peer_id: &str) -> QuarantineToken {
    QuarantineToken {
        token_id: uuid::Uuid::now_v7().to_string(),
        peer_id: peer_id.to_string(),
        issued_at_secs: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    }
}

fn revoke_from_map(
    map: &mut HashMap<String, QuarantineToken>,
    token: QuarantineToken,
) -> Result<(), PeerAdmissionError> {
    match map.remove(&token.peer_id) {
        Some(_) => Ok(()),
        None => Err(PeerAdmissionError::TokenNotFound(token.token_id)),
    }
}

// ── SybilGateAdmissionAdapter ─────────────────────────────────────────────────

/// Wraps [`SybilGate`] behind [`PeerAdmissionContract`].
///
/// Quarantined peers are denied before the sybil gate check runs — this prevents
/// any state mutation inside the gate from occurring on already-quarantined peers.
pub struct SybilGateAdmissionAdapter {
    gate: Mutex<SybilGate>,
    /// peer_id → active QuarantineToken
    quarantined: Mutex<HashMap<String, QuarantineToken>>,
    /// peer_ids that have been admitted at least once — bypass subnet rate limit on reconnect.
    known_peers: Mutex<HashSet<String>>,
    min_collateral_ucr: u128,
}

impl SybilGateAdmissionAdapter {
    pub fn new(min_collateral_ucr: u128) -> Self {
        Self {
            gate: Mutex::new(SybilGate::new()),
            quarantined: Mutex::new(HashMap::new()),
            known_peers: Mutex::new(HashSet::new()),
            min_collateral_ucr,
        }
    }
}

impl PeerAdmissionContract for SybilGateAdmissionAdapter {
    fn evaluate(
        &self,
        peer_id: &str,
        peer_addr: &str,
        collateral_ucr: u128,
        now_unix: u64,
    ) -> AdmissionDecision {
        // Quarantine check runs first — no gate state mutation on quarantined peers.
        if self.quarantined.lock().contains_key(peer_id) {
            return AdmissionDecision::Denied {
                reason: "peer is quarantined".into(),
            };
        }
        let is_known = self.known_peers.lock().contains(peer_id);
        let result = if is_known {
            // Reconnecting peer — collateral check only, no subnet quota consumed.
            self.gate
                .lock()
                .check_collateral_only(collateral_ucr, self.min_collateral_ucr)
        } else {
            self.gate.lock().check_and_record_collateral(
                peer_addr,
                now_unix,
                collateral_ucr,
                self.min_collateral_ucr,
            )
        };
        match result {
            SybilAdmissionResult::Allowed => {
                self.known_peers.lock().insert(peer_id.to_string());
                AdmissionDecision::Admitted
            }
            SybilAdmissionResult::Blocked {
                subnet,
                admitted_in_window,
            } => AdmissionDecision::Denied {
                reason: format!(
                    "subnet {subnet} exceeded rate limit ({admitted_in_window} admitted in window)"
                ),
            },
            SybilAdmissionResult::InsufficientCollateral { required, provided } => {
                AdmissionDecision::Denied {
                    reason: format!(
                        "insufficient collateral: required {required} UCR, provided {provided} UCR"
                    ),
                }
            }
        }
    }

    fn quarantine(&self, peer_id: &str) -> QuarantineToken {
        let token = new_quarantine_token(peer_id);
        self.quarantined
            .lock()
            .insert(peer_id.to_string(), token.clone());
        token
    }

    fn revoke(&self, token: QuarantineToken) -> Result<(), PeerAdmissionError> {
        revoke_from_map(&mut self.quarantined.lock(), token)
    }
}

// ── CartelGuardAdmissionAdapter ───────────────────────────────────────────────

/// Wraps [`CartelGuard`] behind [`PeerAdmissionContract`].
///
/// Cartel detection is a periodic, batch concern: it runs by scanning established
/// replica rows, not on a per-admission basis. `evaluate()` here therefore admits
/// the peer unconditionally (after the quarantine check) and records the peer
/// in the cartel guard's time-lock under a synthetic feature/chunk key so that
/// any subsequent `check_and_slash()` call can observe the registration age.
///
/// The feature_id used for time-lock registration is `"admission"` and chunk_idx
/// is `0` — this is a sentinel that indicates the peer was first seen at this
/// timestamp, giving `check_and_slash` an age signal even when no specific
/// feature is known at admission time.
pub struct CartelGuardAdmissionAdapter {
    guard: CartelGuard,
    /// peer_id → active QuarantineToken
    quarantined: Mutex<HashMap<String, QuarantineToken>>,
}

impl CartelGuardAdmissionAdapter {
    pub fn new() -> Self {
        Self {
            guard: CartelGuard::default(),
            quarantined: Mutex::new(HashMap::new()),
        }
    }

    /// Expose the inner `CartelGuard` for callers that need to run `check_and_slash()`.
    pub fn guard(&self) -> &CartelGuard {
        &self.guard
    }
}

impl Default for CartelGuardAdmissionAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl PeerAdmissionContract for CartelGuardAdmissionAdapter {
    fn evaluate(
        &self,
        peer_id: &str,
        _peer_addr: &str,
        _collateral_ucr: u128,
        now_unix: u64,
    ) -> AdmissionDecision {
        // Quarantine check runs before any guard state mutation.
        if self.quarantined.lock().contains_key(peer_id) {
            return AdmissionDecision::Denied {
                reason: "peer is quarantined".into(),
            };
        }
        // Record the peer's first-seen timestamp in the time-lock.
        // Actual cartel detection runs out-of-band via guard().check_and_slash().
        self.guard.register_chunk(peer_id, "admission", 0, now_unix);
        AdmissionDecision::Admitted
    }

    fn quarantine(&self, peer_id: &str) -> QuarantineToken {
        let token = new_quarantine_token(peer_id);
        self.quarantined
            .lock()
            .insert(peer_id.to_string(), token.clone());
        token
    }

    fn revoke(&self, token: QuarantineToken) -> Result<(), PeerAdmissionError> {
        revoke_from_map(&mut self.quarantined.lock(), token)
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // ── SybilGate adapter ─────────────────────────────────────────────────────

    #[test]
    fn sybil_gate_admits_peer_with_sufficient_collateral() {
        let adapter = SybilGateAdmissionAdapter::new(100);
        let decision = adapter.evaluate("peer-1", "1.2.3.4:9000", 200, 1_000);
        assert_eq!(decision, AdmissionDecision::Admitted);
    }

    #[test]
    fn sybil_gate_denies_quarantined_peer_before_check() {
        let adapter = SybilGateAdmissionAdapter::new(0);
        let token = adapter.quarantine("peer-q");
        // Even with zero collateral requirement and a fresh subnet, quarantine wins.
        let decision = adapter.evaluate("peer-q", "9.9.9.9:9000", 0, 1_000);
        assert_eq!(
            decision,
            AdmissionDecision::Denied {
                reason: "peer is quarantined".into()
            }
        );
        // Clean up — revoke so we can verify revoke path separately
        let _ = adapter.revoke(token);
    }

    #[test]
    fn quarantine_then_revoke_allows_readmission() {
        let adapter = SybilGateAdmissionAdapter::new(0);
        let token = adapter.quarantine("peer-r");

        // While quarantined — denied
        let d1 = adapter.evaluate("peer-r", "2.2.2.2:9000", 0, 1_000);
        assert!(matches!(d1, AdmissionDecision::Denied { .. }));

        // Revoke the token
        adapter.revoke(token).expect("revoke should succeed");

        // Now admitted (sybil gate: 0 collateral requirement, fresh subnet)
        let d2 = adapter.evaluate("peer-r", "2.2.2.2:9000", 0, 2_000);
        assert_eq!(d2, AdmissionDecision::Admitted);
    }

    #[test]
    fn reconnecting_admitted_peer_bypasses_subnet_rate_limit() {
        let adapter = SybilGateAdmissionAdapter::new(0);
        let now = 1_000u64;
        // Admit peer-1 from subnet 3.3.3.x (counts as 1 of 5 slots).
        let d1 = adapter.evaluate("peer-1", "3.3.3.1:9000", 0, now);
        assert_eq!(d1, AdmissionDecision::Admitted);
        // Fill the remaining 4 slots with different peers.
        for i in 2..=5 {
            let _ = adapter.evaluate(&format!("peer-{i}"), &format!("3.3.3.{i}:9000"), 0, now);
        }
        // Subnet is now full — a new peer from 3.3.3.x would be blocked.
        let d_new = adapter.evaluate("peer-99", "3.3.3.99:9000", 0, now);
        assert!(
            matches!(d_new, AdmissionDecision::Denied { .. }),
            "new peer should be blocked"
        );
        // peer-1 reconnects from the same subnet — must be admitted without consuming quota.
        let d_reconnect = adapter.evaluate("peer-1", "3.3.3.1:9000", 0, now + 1);
        assert_eq!(
            d_reconnect,
            AdmissionDecision::Admitted,
            "reconnect must bypass rate limit"
        );
    }

    #[test]
    fn revoke_unknown_token_returns_error() {
        let adapter = SybilGateAdmissionAdapter::new(0);
        let fake_token = QuarantineToken {
            token_id: "00000000-0000-0000-0000-000000000000".into(),
            peer_id: "ghost-peer".into(),
            issued_at_secs: 0,
        };
        let result = adapter.revoke(fake_token);
        assert!(
            matches!(result, Err(PeerAdmissionError::TokenNotFound(_))),
            "revoking an unknown token must return TokenNotFound"
        );
    }

    // ── CartelGuard adapter ───────────────────────────────────────────────────

    #[test]
    fn cartel_guard_adapter_admits_new_peer() {
        let adapter = CartelGuardAdmissionAdapter::new();
        let decision = adapter.evaluate("peer-new", "5.6.7.8:9000", 1_000, 50_000);
        assert_eq!(decision, AdmissionDecision::Admitted);
    }

    #[test]
    fn cartel_guard_adapter_denies_quarantined_peer() {
        let adapter = CartelGuardAdmissionAdapter::new();
        let _token = adapter.quarantine("peer-cq");
        let decision = adapter.evaluate("peer-cq", "5.6.7.8:9000", 1_000, 50_000);
        assert_eq!(
            decision,
            AdmissionDecision::Denied {
                reason: "peer is quarantined".into()
            }
        );
    }

    // ── AdmissionDecision ─────────────────────────────────────────────────────

    #[test]
    fn admission_decision_denied_has_reason() {
        let d = AdmissionDecision::Denied {
            reason: "insufficient collateral: required 100 UCR, provided 0 UCR".into(),
        };
        match d {
            AdmissionDecision::Denied { reason } => {
                assert!(reason.contains("insufficient collateral"));
            }
            other => panic!("expected Denied, got {other:?}"),
        }
    }
}
