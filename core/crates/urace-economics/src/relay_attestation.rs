//! G4 — RelayAttestation ledger — `rep_meta` on free-rail forward volume.
//!
//! Peers that relay MetaOnly traffic earn `rep_meta` credits proportional
//! to the volume they forwarded. This funds free-rail infrastructure
//! without ever minting UCR — the reward is scope-local to the MetaOnly
//! rail (F4 isolation holds).
//!
//! Credits accrue per epoch with a cap so a peer cannot farm rep by
//! self-sending a huge stream. `relay_peer` must differ from both
//! endpoints.
//!
//! Pure policy: the ledger stores attestations and computes the rep delta
//! the caller should credit via `ConsumptionRepLedger` under the
//! MetaOnly scope.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelayAttestation {
    pub relay_peer: String,
    pub from_peer: String,
    pub to_peer: String,
    pub bytes_forwarded: u64,
    pub epoch: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RelayCreditConfig {
    /// Credit awarded per kilobyte forwarded, in rep points × 10^6 (micro-rep).
    /// Default 1000 = 0.001 rep per kB.
    pub micro_rep_per_kb: u64,
    /// Hard cap on micro-rep a single peer can earn in one epoch.
    pub max_micro_rep_per_peer_per_epoch: u64,
}

impl Default for RelayCreditConfig {
    fn default() -> Self {
        Self {
            micro_rep_per_kb: 1_000,
            max_micro_rep_per_peer_per_epoch: 1_000_000_000,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum RelayAttestationError {
    #[error("relay_peer must differ from both endpoints")]
    SelfRelay,
    #[error("zero bytes forwarded is not creditable")]
    ZeroVolume,
    #[error("empty peer identifier")]
    EmptyPeer,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelayAttestationLedger {
    /// `(relay_peer, epoch) → accumulated micro-rep`.
    credits: BTreeMap<(String, u64), u64>,
}

impl RelayAttestationLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an attestation and return the micro-rep delta the caller
    /// should credit to `relay_peer`'s MetaOnly rep. Applies the epoch cap.
    pub fn record(
        &mut self,
        att: &RelayAttestation,
        cfg: &RelayCreditConfig,
    ) -> Result<u64, RelayAttestationError> {
        if att.relay_peer.is_empty() || att.from_peer.is_empty() || att.to_peer.is_empty() {
            return Err(RelayAttestationError::EmptyPeer);
        }
        if att.relay_peer == att.from_peer || att.relay_peer == att.to_peer {
            return Err(RelayAttestationError::SelfRelay);
        }
        if att.bytes_forwarded == 0 {
            return Err(RelayAttestationError::ZeroVolume);
        }

        let kb = att.bytes_forwarded / 1024;
        let raw_delta = kb.saturating_mul(cfg.micro_rep_per_kb);

        let key = (att.relay_peer.clone(), att.epoch);
        let already = *self.credits.get(&key).unwrap_or(&0);
        let headroom = cfg.max_micro_rep_per_peer_per_epoch.saturating_sub(already);
        let delta = raw_delta.min(headroom);
        if delta > 0 {
            self.credits.insert(key, already.saturating_add(delta));
        }
        Ok(delta)
    }

    /// Total micro-rep credited to `peer` across all epochs.
    pub fn total_micro_rep(&self, peer: &str) -> u64 {
        self.credits
            .iter()
            .filter(|((p, _), _)| p == peer)
            .map(|(_, v)| *v)
            .sum()
    }

    /// Micro-rep credited to `peer` inside a specific epoch.
    pub fn micro_rep_in_epoch(&self, peer: &str, epoch: u64) -> u64 {
        *self.credits.get(&(peer.to_owned(), epoch)).unwrap_or(&0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn att(relay: &str, from: &str, to: &str, bytes: u64, epoch: u64) -> RelayAttestation {
        RelayAttestation {
            relay_peer: relay.into(),
            from_peer: from.into(),
            to_peer: to.into(),
            bytes_forwarded: bytes,
            epoch,
        }
    }

    #[test]
    fn g4_basic_credit() {
        let mut l = RelayAttestationLedger::new();
        let cfg = RelayCreditConfig::default();
        let d = l.record(&att("r", "a", "b", 1024 * 10, 1), &cfg).unwrap();
        // 10 kB × 1_000 micro-rep/kB = 10_000
        assert_eq!(d, 10_000);
        assert_eq!(l.micro_rep_in_epoch("r", 1), 10_000);
    }

    #[test]
    fn g4_zero_volume_rejected() {
        let mut l = RelayAttestationLedger::new();
        let cfg = RelayCreditConfig::default();
        assert!(matches!(
            l.record(&att("r", "a", "b", 0, 1), &cfg),
            Err(RelayAttestationError::ZeroVolume)
        ));
    }

    #[test]
    fn g4_self_relay_rejected_as_sender() {
        let mut l = RelayAttestationLedger::new();
        let cfg = RelayCreditConfig::default();
        assert!(matches!(
            l.record(&att("a", "a", "b", 1024, 1), &cfg),
            Err(RelayAttestationError::SelfRelay)
        ));
    }

    #[test]
    fn g4_self_relay_rejected_as_receiver() {
        let mut l = RelayAttestationLedger::new();
        let cfg = RelayCreditConfig::default();
        assert!(matches!(
            l.record(&att("b", "a", "b", 1024, 1), &cfg),
            Err(RelayAttestationError::SelfRelay)
        ));
    }

    #[test]
    fn g4_empty_peer_rejected() {
        let mut l = RelayAttestationLedger::new();
        let cfg = RelayCreditConfig::default();
        assert!(matches!(
            l.record(&att("", "a", "b", 1024, 1), &cfg),
            Err(RelayAttestationError::EmptyPeer)
        ));
    }

    #[test]
    fn g4_epoch_cap_enforced() {
        let mut l = RelayAttestationLedger::new();
        let cfg = RelayCreditConfig {
            micro_rep_per_kb: 1_000,
            max_micro_rep_per_peer_per_epoch: 5_000,
        };
        // 10 kB × 1_000 = 10_000, but cap is 5_000 → delta clamped.
        let d = l.record(&att("r", "a", "b", 1024 * 10, 1), &cfg).unwrap();
        assert_eq!(d, 5_000);
        // Another attestation in the same epoch earns 0.
        let d2 = l.record(&att("r", "a", "c", 1024 * 10, 1), &cfg).unwrap();
        assert_eq!(d2, 0);
        // Next epoch resets the cap.
        let d3 = l.record(&att("r", "a", "c", 1024 * 10, 2), &cfg).unwrap();
        assert_eq!(d3, 5_000);
    }

    #[test]
    fn g4_sub_kb_bytes_truncate_to_zero() {
        // 1023 bytes → 0 kB → 0 credit. Not an error, just no reward.
        let mut l = RelayAttestationLedger::new();
        let cfg = RelayCreditConfig::default();
        let d = l.record(&att("r", "a", "b", 1023, 1), &cfg).unwrap();
        assert_eq!(d, 0);
    }

    #[test]
    fn g4_total_micro_rep_sums_across_epochs() {
        let mut l = RelayAttestationLedger::new();
        let cfg = RelayCreditConfig::default();
        l.record(&att("r", "a", "b", 1024 * 10, 1), &cfg).unwrap();
        l.record(&att("r", "a", "b", 1024 * 5, 2), &cfg).unwrap();
        assert_eq!(l.total_micro_rep("r"), 15_000);
    }

    #[test]
    fn g4_distinct_relays_tracked_separately() {
        let mut l = RelayAttestationLedger::new();
        let cfg = RelayCreditConfig::default();
        l.record(&att("r1", "a", "b", 1024 * 10, 1), &cfg).unwrap();
        l.record(&att("r2", "a", "b", 1024 * 20, 1), &cfg).unwrap();
        assert_eq!(l.micro_rep_in_epoch("r1", 1), 10_000);
        assert_eq!(l.micro_rep_in_epoch("r2", 1), 20_000);
    }
}
