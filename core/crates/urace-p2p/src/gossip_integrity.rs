//! M16 — Gossip integrity: unsigned or expired gossip is rejected.
//!
//! Structural validation of signed gossip messages. Full Ed25519 signature
//! verification is performed at the call site using `urace_crypto::verify_signature`;
//! this module enforces non-empty hex signature and freshness requirements.
//!
//! For typed envelopes (`GossipEnvelope`) use `verify_typed_gossip` which
//! delegates to `gossip_registry::validate_envelope_structural`.

use crate::gossip_registry::{validate_envelope_structural, GossipEnvelope};

/// Maximum age of a gossip message before it is considered expired.
pub const GOSSIP_MAX_AGE_SECS: u64 = 300; // 5 minutes

/// Result of verifying a gossip message.
#[derive(Debug, Clone, PartialEq)]
pub enum GossipVerifyResult {
    /// Message passes all structural checks.
    Valid,
    /// No signature was provided.
    MissingSignature,
    /// Signature is present but malformed (not valid hex or wrong length).
    InvalidSignature,
    /// Message timestamp is older than `GOSSIP_MAX_AGE_SECS`.
    Expired { age_secs: u64 },
    /// Message kind does not match the expected kind at this endpoint.
    WrongMessageKind,
}

/// A gossip message with an Ed25519 signature.
pub struct SignedGossip {
    /// JSON-serialized `NodeInfo` payload.
    pub payload: Vec<u8>,
    /// Peer ID of the signer.
    pub signer_peer_id: String,
    /// Ed25519 signature over `payload`, encoded as lowercase hex.
    /// Ed25519 signatures are 64 bytes → 128 hex characters.
    pub signature_hex: String,
    /// Unix timestamp (seconds) at which the message was signed.
    pub signed_at_secs: u64,
}

/// Verify a gossip message structurally.
///
/// Checks:
/// 1. `signature_hex` is non-empty.
/// 2. `signature_hex` decodes to valid hex (non-empty bytes).
/// 3. Message age < `GOSSIP_MAX_AGE_SECS`.
///
/// Full Ed25519 verification (public key lookup + signature math) is left to
/// the call site.
pub fn verify_gossip(msg: &SignedGossip, now_secs: u64) -> GossipVerifyResult {
    // 1. Signature must be non-empty.
    if msg.signature_hex.is_empty() {
        return GossipVerifyResult::MissingSignature;
    }

    // 2. Signature must be valid hex.
    if hex::decode(&msg.signature_hex).is_err() {
        return GossipVerifyResult::InvalidSignature;
    }

    // 3. Check expiry.
    let age_secs = now_secs.saturating_sub(msg.signed_at_secs);
    if age_secs >= GOSSIP_MAX_AGE_SECS {
        return GossipVerifyResult::Expired { age_secs };
    }

    GossipVerifyResult::Valid
}

/// Verify a typed `GossipEnvelope` structurally (freshness, payload size, hex format).
///
/// This wraps `gossip_registry::validate_envelope_structural` and translates errors
/// into `GossipVerifyResult`.  Full Ed25519 key verification is left to the call site
/// via `gossip_registry::validate_envelope_with_key`.
pub fn verify_typed_gossip(env: &GossipEnvelope, now_secs: u64) -> GossipVerifyResult {
    use crate::gossip_registry::GossipRegistryError;
    match validate_envelope_structural(env, now_secs) {
        Ok(()) => GossipVerifyResult::Valid,
        Err(GossipRegistryError::Expired { age_secs }) => {
            GossipVerifyResult::Expired { age_secs }
        }
        Err(GossipRegistryError::SignatureInvalid) => GossipVerifyResult::InvalidSignature,
        Err(GossipRegistryError::PayloadTooLarge { .. }) => GossipVerifyResult::InvalidSignature,
        Err(GossipRegistryError::UnknownKind(_)) => GossipVerifyResult::WrongMessageKind,
    }
}

// ── SEC-11 — Live inbound gossip verification gate ────────────────────────────

/// Result of the inbound gossip admission decision.
#[derive(Debug, Clone, PartialEq)]
pub enum GossipInboundVerdict {
    /// Structural checks pass; message may be processed.
    Accept,
    /// Message must be dropped — do not process or forward.
    Drop(String),
}

/// Inbound gossip gate: verify structural integrity of a `GossipEnvelope` before
/// processing it on the live P2P path.
///
/// This is the enforcement point for SEC-11 (CRY-01): all inbound gossip must
/// pass structural Ed25519 format checks before the payload is acted upon.
/// Messages with invalid or missing signatures are dropped immediately.
///
/// Full Ed25519 key verification (public-key lookup + math) is performed by
/// `validate_envelope_with_key` once the peer's public key is resolved.
/// This function is the fast-path gate that runs on every inbound message.
pub fn gate_inbound_gossip(env: &GossipEnvelope, now_secs: u64) -> GossipInboundVerdict {
    match verify_typed_gossip(env, now_secs) {
        GossipVerifyResult::Valid => GossipInboundVerdict::Accept,
        GossipVerifyResult::MissingSignature => {
            GossipInboundVerdict::Drop("missing signature".to_owned())
        }
        GossipVerifyResult::InvalidSignature => {
            GossipInboundVerdict::Drop("invalid signature format".to_owned())
        }
        GossipVerifyResult::Expired { age_secs } => {
            GossipInboundVerdict::Drop(format!("message expired: {age_secs}s old"))
        }
        GossipVerifyResult::WrongMessageKind => {
            GossipInboundVerdict::Drop("wrong message kind".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_msg(sig: &str, signed_at: u64) -> SignedGossip {
        SignedGossip {
            payload: b"{}".to_vec(),
            signer_peer_id: "peer-a".into(),
            signature_hex: sig.to_string(),
            signed_at_secs: signed_at,
        }
    }

    #[test]
    fn empty_signature_rejected() {
        let msg = make_msg("", 1_000_000);
        assert_eq!(
            verify_gossip(&msg, 1_000_000),
            GossipVerifyResult::MissingSignature
        );
    }

    #[test]
    fn expired_message_rejected() {
        // now - signed_at = 400 > 300
        let now = 1_000_400u64;
        let signed_at = 1_000_000u64;
        // Valid hex signature (doesn't matter what it is for this test)
        let sig = "deadbeef";
        let msg = make_msg(sig, signed_at);
        assert!(
            matches!(
                verify_gossip(&msg, now),
                GossipVerifyResult::Expired { age_secs: 400 }
            ),
            "message older than 300s must be expired"
        );
    }

    #[test]
    fn valid_gossip_accepted() {
        let now = 1_000_100u64;
        let signed_at = 1_000_000u64;
        // 128-char hex string simulating an Ed25519 sig (64 bytes).
        let sig = "a".repeat(128);
        let msg = make_msg(&sig, signed_at);
        assert_eq!(
            verify_gossip(&msg, now),
            GossipVerifyResult::Valid,
            "non-empty hex sig within TTL must be valid"
        );
    }

    // ── SEC-11 — Live inbound gate ────────────────────────────────────────────

    use crate::gossip_registry::GossipMessageKind;
    use crate::gossip_registry::GossipEnvelope;

    fn make_envelope(sig: &str, signed_at: u64) -> GossipEnvelope {
        GossipEnvelope {
            kind: GossipMessageKind::PeerAnnounce,
            payload: b"{}".to_vec(),
            signer_peer_id: "peer-sec11".into(),
            signature_hex: sig.to_string(),
            signed_at_secs: signed_at,
            nonce_hex: None,
        }
    }

    #[test]
    fn test_gossip_inbound_requires_valid_signature() {
        // SEC-11 (CRY-01): gossip inbound gate must reject missing/invalid signatures.
        let now = 1_000_100u64;
        let fresh = 1_000_000u64;

        // 1. No signature → Drop.
        let env_no_sig = make_envelope("", fresh);
        let verdict = gate_inbound_gossip(&env_no_sig, now);
        assert!(
            matches!(verdict, GossipInboundVerdict::Drop(_)),
            "missing signature must be dropped: {verdict:?}"
        );

        // 2. Invalid hex (wrong length) → Drop.
        let env_bad_sig = make_envelope("deadbeef", fresh); // too short
        let verdict = gate_inbound_gossip(&env_bad_sig, now);
        assert!(
            matches!(verdict, GossipInboundVerdict::Drop(_)),
            "invalid signature format must be dropped: {verdict:?}"
        );

        // 3. Expired message → Drop.
        let env_expired = make_envelope(&"ab".repeat(64), fresh - 1000);
        let verdict = gate_inbound_gossip(&env_expired, now + 1000);
        assert!(
            matches!(verdict, GossipInboundVerdict::Drop(_)),
            "expired message must be dropped: {verdict:?}"
        );

        // 4. Valid structural signature → Accept (full Ed25519 math is caller's responsibility).
        let env_valid = make_envelope(&"ab".repeat(64), fresh);
        let verdict = gate_inbound_gossip(&env_valid, now);
        assert_eq!(
            verdict,
            GossipInboundVerdict::Accept,
            "structurally valid signature must be accepted"
        );
    }
}
