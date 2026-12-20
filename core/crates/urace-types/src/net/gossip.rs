//! Gossip message boundary types.
//!
//! Adding a new application message type = add a variant here + a tag byte.
//! No change to `urace-p2p` required.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Maximum payload size for a gossip envelope (64 KiB).
pub const MAX_GOSSIP_PAYLOAD_BYTES: usize = 65_536;

/// Freshness window: gossip older than this is rejected.
pub const GOSSIP_MAX_AGE_SECS: u64 = 300;

// ── kind ──────────────────────────────────────────────────────────────────────

/// Typed gossip message kinds.
///
/// Each variant has a unique `tag_byte()` used for Ed25519 signature domain
/// separation: `canonical_bytes = [tag_byte()] ++ payload`.
///
/// Adding a new application message type here does not require any change in
/// `urace-p2p` — the P2P layer routes by tag byte, not by semantic meaning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize,
         strum_macros::Display, strum_macros::IntoStaticStr)]
pub enum GossipMessageKind {
    /// Peer joining or updating DHT state.
    PeerAnnounce,
    /// Post-deployment outcome report (product feedback loop).
    OutcomeSignal,
    /// Executor capability / skill claim.
    SkillDeclaration,
    /// Goal propagation across peers (goal-driven work surfacing).
    GoalBroadcast,
    /// Reputation delta from scoring.
    ReputationUpdate,
    /// New work item available.
    WorkListing,
    /// State root hash broadcast (M27).
    StateRoot,
    /// Broadcast when a capability's quality score hits the decay floor and it is force-deprecated.
    CapabilityDeprecation {
        feature_id: String,
        floor_hit_epoch: u64,
    },
    /// Broadcast when a borrow is settled with a valid payment proof.
    BorrowAnnouncement {
        feature_id: String,
        proof_id: String,
        amount_ucr: u64,
    },
}

impl GossipMessageKind {
    /// Unique tag byte for signature domain separation.
    pub fn tag_byte(&self) -> u8 {
        match self {
            GossipMessageKind::PeerAnnounce             => 0x01,
            GossipMessageKind::OutcomeSignal            => 0x02,
            GossipMessageKind::SkillDeclaration         => 0x03,
            GossipMessageKind::GoalBroadcast            => 0x04,
            GossipMessageKind::ReputationUpdate         => 0x05,
            GossipMessageKind::WorkListing              => 0x06,
            GossipMessageKind::StateRoot                => 0x07,
            GossipMessageKind::CapabilityDeprecation { .. } => 0x08,
            GossipMessageKind::BorrowAnnouncement { .. } => 0x09,
        }
    }

    pub fn as_str(&self) -> &'static str {
        self.into()
    }

    /// Parse a `GossipMessageKind` from its string representation.
    ///
    /// Prefer using the `std::str::FromStr` trait impl (`s.parse::<GossipMessageKind>()`).
    pub fn parse(s: &str) -> Result<Self, GossipRegistryError> {
        s.parse()
    }
}

impl std::str::FromStr for GossipMessageKind {
    type Err = GossipRegistryError;

    fn from_str(s: &str) -> Result<Self, GossipRegistryError> {
        match s {
            "PeerAnnounce"           => Ok(GossipMessageKind::PeerAnnounce),
            "OutcomeSignal"          => Ok(GossipMessageKind::OutcomeSignal),
            "SkillDeclaration"       => Ok(GossipMessageKind::SkillDeclaration),
            "GoalBroadcast"          => Ok(GossipMessageKind::GoalBroadcast),
            "ReputationUpdate"       => Ok(GossipMessageKind::ReputationUpdate),
            "WorkListing"            => Ok(GossipMessageKind::WorkListing),
            "StateRoot"              => Ok(GossipMessageKind::StateRoot),
            // CapabilityDeprecation carries fields; parse by prefix tag only.
            "CapabilityDeprecation"  => Ok(GossipMessageKind::CapabilityDeprecation {
                feature_id: String::new(),
                floor_hit_epoch: 0,
            }),
            // BorrowAnnouncement carries fields; parse by prefix tag only.
            "BorrowAnnouncement" => Ok(GossipMessageKind::BorrowAnnouncement {
                feature_id: String::new(),
                proof_id: String::new(),
                amount_ucr: 0,
            }),
            other                    => Err(GossipRegistryError::UnknownKind(other.to_string())),
        }
    }
}

// ── envelope ──────────────────────────────────────────────────────────────────

/// A typed, signed gossip envelope.
///
/// Constructed by application crates; validated and routed by `urace-p2p`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GossipEnvelope {
    pub kind: GossipMessageKind,
    /// Serialised inner message payload.
    pub payload: Vec<u8>,
    pub signer_peer_id: String,
    /// Ed25519 signature over `(kind.tag_byte() || payload)`, lowercase hex.
    /// Must be exactly 128 hex characters (64 bytes).
    pub signature_hex: String,
    /// Unix timestamp (seconds) at which the message was signed.
    pub signed_at_secs: u64,
    /// Optional cryptographic nonce for replay protection.
    /// 32 random bytes encoded as lowercase hex (64 chars).
    /// When present, the replay guard validates this nonce is unique in its window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonce_hex: Option<String>,
}

// ── errors ────────────────────────────────────────────────────────────────────

#[derive(Debug, Error, PartialEq)]
pub enum GossipRegistryError {
    #[error("unknown gossip kind: {0}")]
    UnknownKind(String),
    #[error("signature invalid")]
    SignatureInvalid,
    #[error("message expired: age {age_secs}s")]
    Expired { age_secs: u64 },
    #[error("payload too large: {size} bytes (max {max})")]
    PayloadTooLarge { size: usize, max: usize },
}

// ── tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_roundtrip_all_variants() {
        let names = [
            "PeerAnnounce", "OutcomeSignal", "SkillDeclaration", "GoalBroadcast",
            "ReputationUpdate", "WorkListing", "StateRoot", "CapabilityDeprecation",
            "BorrowAnnouncement",
        ];
        for name in &names {
            // Field-carrying variants parse returns default-field values.
            // as_str() uses strum's IntoStaticStr which only knows the variant name.
            let kind: GossipMessageKind = name.parse().unwrap();
            assert_eq!(kind.as_str(), *name);
        }
    }

    #[test]
    fn unknown_kind_errors() {
        assert_eq!(
            "Bogus".parse::<GossipMessageKind>(),
            Err(GossipRegistryError::UnknownKind("Bogus".into()))
        );
    }

    #[test]
    fn parse_helper_delegates_to_from_str() {
        let kind = GossipMessageKind::parse("StateRoot").unwrap();
        assert_eq!(kind, GossipMessageKind::StateRoot);
    }

    #[test]
    fn tag_bytes_are_unique() {
        use std::collections::HashSet;
        let tags: HashSet<u8> = [
            GossipMessageKind::PeerAnnounce,
            GossipMessageKind::OutcomeSignal,
            GossipMessageKind::SkillDeclaration,
            GossipMessageKind::GoalBroadcast,
            GossipMessageKind::ReputationUpdate,
            GossipMessageKind::WorkListing,
            GossipMessageKind::StateRoot,
            GossipMessageKind::CapabilityDeprecation {
                feature_id: String::new(),
                floor_hit_epoch: 0,
            },
            GossipMessageKind::BorrowAnnouncement {
                feature_id: String::new(),
                proof_id: String::new(),
                amount_ucr: 0,
            },
        ]
        .iter()
        .map(|k| k.tag_byte())
        .collect();
        assert_eq!(tags.len(), 9);
    }

    #[test]
    fn borrow_announcement_has_expected_tag() {
        let kind = GossipMessageKind::BorrowAnnouncement {
            feature_id: "feat-1".into(),
            proof_id: "ln:inv-abc".into(),
            amount_ucr: 500,
        };
        assert_eq!(kind.tag_byte(), 0x09);
    }

    #[test]
    fn envelope_is_serializable() {
        let env = GossipEnvelope {
            kind: GossipMessageKind::OutcomeSignal,
            payload: b"test".to_vec(),
            signer_peer_id: "peer-1".into(),
            signature_hex: "ab".repeat(64),
            signed_at_secs: 1_000_000,
            nonce_hex: None,
        };
        let json = serde_json::to_string(&env).unwrap();
        let back: GossipEnvelope = serde_json::from_str(&json).unwrap();
        assert_eq!(back.kind, GossipMessageKind::OutcomeSignal);
        assert_eq!(back.payload, b"test");
    }

    #[test]
    fn error_display_is_readable() {
        let e = GossipRegistryError::UnknownKind("Foo".into());
        assert!(e.to_string().contains("Foo"));
        let e2 = GossipRegistryError::Expired { age_secs: 400 };
        assert!(e2.to_string().contains("400"));
    }
}
